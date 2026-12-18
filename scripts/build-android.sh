#!/usr/bin/env bash
# Builds the Android app for steel_app, and signs it so a phone will install it.
#
#   scripts/build-android.sh
#   -> dist/steel_<version>_android.apk
#
# What has to be installed, once:
#
#   apt-get install -y openjdk-21-jdk-headless unzip
#   # Android command-line tools into $ANDROID_HOME, then:
#   sdkmanager "platform-tools" "platforms;android-34" "build-tools;34.0.0" "ndk;27.1.12297006"
#   rustup target add aarch64-linux-android armv7-linux-androideabi \
#                     i686-linux-android x86_64-linux-android
#   cargo tauri android init            # once, generates steel_app/gen/android
#
# Release rather than debug: the debug APK carries symbols for every architecture and is
# 411 MB against 42 MB for this one, which matters when it is downloaded over a venue's
# connection.
#
# **Signing.** Android will not install an unsigned APK, and an app updates only from the
# same key it was signed with — so the keystore below is the identity of this application
# for as long as anybody has it installed. `STEEL_ANDROID_KEYSTORE` should point at a real
# one that is backed up somewhere safe. Without it this script makes a throwaway key so
# there is something installable to test with, and says so.
set -euo pipefail
cd "$(dirname "$0")/.."

: "${ANDROID_HOME:?set ANDROID_HOME to your Android SDK}"
: "${NDK_HOME:=$ANDROID_HOME/ndk/27.1.12297006}"
export ANDROID_HOME NDK_HOME
export JAVA_HOME="${JAVA_HOME:-/usr/lib/jvm/java-21-openjdk-amd64}"

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
apksigner=$(find "$ANDROID_HOME/build-tools" -name apksigner | sort | tail -1)
[ -n "$apksigner" ] || { echo "no apksigner in $ANDROID_HOME/build-tools" >&2; exit 1; }

cargo tauri android build --apk "$@"

unsigned=$(find steel_app/gen/android -name '*-release-unsigned.apk' | head -1)
[ -n "$unsigned" ] || { echo "no unsigned APK was produced" >&2; exit 1; }

keystore="${STEEL_ANDROID_KEYSTORE:-}"
store_pass="${STEEL_ANDROID_KEYSTORE_PASS:-steeldev}"
key_alias="${STEEL_ANDROID_KEY_ALIAS:-steel}"
if [ -z "$keystore" ]; then
  keystore=.keystore/steel-dev.jks
  if [ ! -f "$keystore" ]; then
    echo "no STEEL_ANDROID_KEYSTORE: making a throwaway key at $keystore" >&2
    echo "an app updates only from the key it was signed with — use a real one to ship" >&2
    mkdir -p .keystore
    keytool -genkeypair -v -keystore "$keystore" -alias "$key_alias" -keyalg RSA \
      -keysize 2048 -validity 10000 -storepass "$store_pass" -keypass "$store_pass" \
      -dname "CN=steel dev, O=steel, C=HU" >/dev/null
  fi
fi

mkdir -p dist
out="dist/steel-${version}-android.apk"
"$apksigner" sign --ks "$keystore" --ks-pass "pass:$store_pass" \
  --key-pass "pass:$store_pass" --out "$out" "$unsigned"
"$apksigner" verify --print-certs "$out" | head -2

echo
echo "apk: $out"
echo "offer it with:"
echo "  export STEEL_APP_DOWNLOAD_ANDROID=$PWD/$out"
