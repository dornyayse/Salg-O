#!/usr/bin/env bash
# Building the APK on this machine, the way CI does.
#
#   scripts/android-build-local.sh            build and sign
#   scripts/android-build-local.sh --install  build, sign, and put it on the phone
#
# Why this exists beside `build-android.sh`: that one is written for a machine set up for
# Android work — ANDROID_HOME exported, a JDK on PATH, the NDK where sdkmanager put it. This
# one finds the pieces where a developer's machine actually has them, and works around a
# Windows problem described below. It is what makes the station testable without a CI round
# trip, and for hardware the only test that counts is the one with the cable in it.
#
# Installed once, all zips and no installers (versions from `.github/android.Dockerfile`,
# deliberately — an APK that only builds here is not evidence about the one that ships):
#   * Temurin 21                      -> %LOCALAPPDATA%\Android\jdk
#   * commandlinetools 13114758       -> %LOCALAPPDATA%\Android\Sdk\cmdline-tools\latest
#   * NDK r27c (27.2.12479018)        -> %LOCALAPPDATA%\Android\Sdk\ndk\android-ndk-r27c
#   * sdkmanager "platforms;android-36" "build-tools;35.0.0" "platform-tools"
#   * cargo install tauri-cli --version "^2.11"
#
# # Why this does not simply run `cargo tauri android build`
#
# On Windows it cannot. The CLI links the built `.so` into `jniLibs` with a **symbolic
# link**, which Windows refuses without Developer Mode — an administrator setting, on a
# machine that otherwise needs none. So the three things that step does are done here
# instead: build the library, copy it into place, and run Gradle directly with the Rust task
# excluded (it would call back into the CLI, which only works when the CLI is driving).
#
# Everything else is the CLI's, including generating the Gradle project, so this stays a
# shortcut around one platform limitation rather than a second way of building the app.
set -euo pipefail
cd "$(dirname "$0")/.."

ROOT="${LOCALAPPDATA:-$HOME}/Android"
export ANDROID_HOME="${ANDROID_HOME:-$ROOT/Sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export NDK_HOME="${NDK_HOME:-$ANDROID_HOME/ndk/android-ndk-r27c}"
export ANDROID_NDK_ROOT="$NDK_HOME"
if [ -z "${JAVA_HOME:-}" ]; then
  JAVA_HOME=$(find "$ROOT/jdk" -maxdepth 1 -type d -name 'jdk-*' 2>/dev/null | head -1)
  export JAVA_HOME
fi
[ -d "${JAVA_HOME:-}" ] || { echo "no JDK under $ROOT/jdk; set JAVA_HOME" >&2; exit 1; }
[ -d "$NDK_HOME" ] || { echo "no NDK at $NDK_HOME; set NDK_HOME" >&2; exit 1; }
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$PATH"

# The cross-compiler for the Rust half.
. scripts/android-env.sh >/dev/null

# `beforeBuildCommand` is blanked below for the reason CI blanks it — Tauri runs it from the
# repo root, where there is no package.json — so the frontend is built here instead. Both
# bundles: rust-embed resolves the folder at compile time whatever the target.
#
# **Always, not when `dist/` is missing.** Skipping it when the folder exists is how a build
# ships the frontend from an hour ago while reporting success in one second — the failure
# has no symptom except a change that did not happen, and this repository has been caught by
# the stale-embedded-frontend version of it more than once. `SKIP_FRONTEND=1` is there for
# somebody iterating on the Rust side who knows the bundles are current.
if [ "${SKIP_FRONTEND:-}" = "1" ]; then
  echo "== SKIP_FRONTEND=1: using whatever is already in steel_ui/dist"
else
  echo "== building the frontend bundles"
  npm --prefix steel_ui run build:app
fi

echo "== generating the Gradle project"
# `/gen` is git-ignored and regenerated per build. `cargo tauri`, not the npm `tauri`: `init`
# records how it was invoked so Gradle can call back into it.
#
# **Before the Rust build, not after.** Which Gradle modules exist is decided by
# `tauri.settings.gradle`, and that file is written by **tauri-build** — the app's own build
# script — from the `DEP_*_ANDROID_LIBRARY_PATH` variables its plugin dependencies export.
# It writes into `gen/android`, so it can only do that once `init` has made it. Build first
# and a newly added plugin is missing from the Gradle project: its Kotlin is never compiled,
# the APK builds and installs perfectly, and the app dies at startup with
# `ClassNotFoundException` for the plugin class, which names everything except the reason.
(cd steel_app && cargo tauri android init)

echo "== building the Rust library for aarch64 (through the CLI, which then fails)"
# **The CLI does the Rust half, and is expected to fail at the end of it.**
#
# A plain `cargo build` is not enough, and the reasons are all environment the CLI sets:
# `TAURI_ANDROID_PROJECT_PATH`, without which `tauri-build` never writes
# `tauri.settings.gradle` and every plugin's Kotlin is silently left out of the APK; and
# wry's `WRY_ANDROID_*`, without which `TauriActivity` — which `MainActivity` extends — is
# never generated and the app's own Kotlin does not compile. Setting them by hand here would
# be this script guessing at another program's contract, and getting it wrong looks like a
# successful build.
#
# So the CLI is run and allowed to get as far as it can. What it cannot do on Windows is the
# very last step, linking the built `.so` into `jniLibs` with a **symbolic link**, which the
# OS refuses without Developer Mode — an administrator setting. That failure is caught, the
# copy is made below, and Gradle is driven directly.
#
# EXTRA_FEATURES lets a local build add `inspector` — the web inspector, for looking at the
# page running on a phone — without that ever being what CI produces.
set +e
(cd steel_app && cargo tauri android build --apk --target aarch64 \
    --features "custom-protocol${EXTRA_FEATURES:+,$EXTRA_FEATURES}" \
    --config '{"build":{"beforeBuildCommand":""}}') 2>&1 | tee "$PWD/.android-build.log"
set -e

lib=target/aarch64-linux-android/release/libsteel_app_lib.so
[ -f "$lib" ] || {
  echo "the Rust library was not produced — this is a real failure, not the symlink one:" >&2
  tail -20 "$PWD/.android-build.log" >&2
  exit 1
}
# The one failure that is expected. Anything else that stopped the CLI is worth seeing,
# because past here the build carries on and would otherwise ship whatever was left behind.
if ! grep -qi 'symbolic link\|symlink' "$PWD/.android-build.log"; then
  if grep -qiE '^ *Error|error:' "$PWD/.android-build.log"; then
    echo "the CLI failed for a reason that is not the symlink; not continuing" >&2
    grep -iE '^ *Error|error:' "$PWD/.android-build.log" | head -5 >&2
    exit 1
  fi
fi
rm -f "$PWD/.android-build.log"

# What the two steps above were for. A plugin that emits an android library path but does
# not appear here is one whose Kotlin will not be compiled, and the failure is at run time.
for plugin in tauri-plugin-si-usb tauri-plugin-bt-print; do
  grep -q "$plugin" steel_app/gen/android/tauri.settings.gradle 2>/dev/null \
    || { echo "$plugin is not in the Gradle project; its Kotlin would not be built" >&2; exit 1; }
done

# The launcher artwork, which `init` has just replaced with the framework's. Same copy CI
# makes, and for the same reason.
cp -r steel_app/icons/android/* steel_app/gen/android/app/src/main/res/

# The copy that stands in for the CLI's symlink.
jni=steel_app/gen/android/app/src/main/jniLibs/arm64-v8a
mkdir -p "$jni"
cp -f "$lib" "$jni/"

echo "== assembling the APK"
(cd steel_app/gen/android && ./gradlew :app:assembleArm64Release -x :app:rustBuildArm64Release)

unsigned=$(find steel_app/gen/android -name '*-release-unsigned.apk' | head -1)
[ -n "$unsigned" ] || { echo "no unsigned APK was produced" >&2; exit 1; }

# Android will not install an unsigned APK, and an app updates only from the key it was
# signed with — so a local build replaces a local build, and going back to a CI-signed one
# means uninstalling first. That is a real trap and the reason it is written down here.
keystore="${STEEL_ANDROID_KEYSTORE:-.keystore/steel-dev.jks}"
store_pass="${STEEL_ANDROID_KEYSTORE_PASS:-steeldev}"
key_alias="${STEEL_ANDROID_KEY_ALIAS:-steel}"
if [ ! -f "$keystore" ]; then
  echo "== making a throwaway signing key at $keystore"
  mkdir -p "$(dirname "$keystore")"
  keytool -genkeypair -v -keystore "$keystore" -alias "$key_alias" -keyalg RSA \
    -keysize 2048 -validity 10000 -storepass "$store_pass" -keypass "$store_pass" \
    -dname "CN=steel dev, O=steel, C=HU" >/dev/null
fi

apksigner=$(find "$ANDROID_HOME/build-tools" \( -name 'apksigner.bat' -o -name 'apksigner' \) | sort | tail -1)
[ -n "$apksigner" ] || { echo "no apksigner in $ANDROID_HOME/build-tools" >&2; exit 1; }
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
mkdir -p dist
out="dist/steel-${version}-android-local.apk"
"$apksigner" sign --ks "$keystore" --ks-pass "pass:$store_pass" \
  --key-pass "pass:$store_pass" --out "$out" "$unsigned"

echo
echo "apk: $out"

if [ "${1:-}" = "--install" ]; then
  scripts/android-device.sh install "$out"
fi
