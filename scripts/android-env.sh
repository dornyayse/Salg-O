# Cross-compiling the Rust side for Android without the whole SDK.
#
# `cargo check` alone is not enough for this workspace: `ring` and `aws-lc-sys` compile C in
# their build scripts, so even checking needs a cross-compiler. The NDK is the only part
# required for that — Gradle, the SDK and a JDK are the APK's business, and the APK is built
# in CI. So this is what makes `cargo check --target aarch64-linux-android` work on a
# development machine, and it is worth having because the Android-only code paths
# (`transport/cp210x`, the platform USB hook) are otherwise verified nowhere until CI.
#
#   . scripts/android-env.sh
#   cargo check -p steel_app --target aarch64-linux-android
#
# Install the NDK by unzipping it; nothing here needs an installer:
#   https://dl.google.com/android/repository/android-ndk-r27c-windows.zip
NDK="${ANDROID_NDK_ROOT:-${LOCALAPPDATA:-$HOME}/Android/Sdk/ndk/android-ndk-r27c}"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) HOST=windows-x86_64; EXT=.cmd ;;
  Darwin)               HOST=darwin-x86_64;  EXT= ;;
  *)                    HOST=linux-x86_64;   EXT= ;;
esac
BIN="$NDK/toolchains/llvm/prebuilt/$HOST/bin"
if [ ! -d "$BIN" ]; then
  echo "no NDK at $NDK — set ANDROID_NDK_ROOT, or unzip r27c there" >&2
  return 1 2>/dev/null || exit 1
fi
# API 24, matching `minSdk` in the plugin's build.gradle.kts. A mismatch here compiles
# against symbols the phone's libc may not have, and the failure is at load time.
export ANDROID_NDK_ROOT="$NDK"
export PATH="$BIN:$PATH"
export CC_aarch64_linux_android="$BIN/aarch64-linux-android24-clang$EXT"
export CXX_aarch64_linux_android="$BIN/aarch64-linux-android24-clang++$EXT"
export AR_aarch64_linux_android="$BIN/llvm-ar${EXT:+.exe}"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
echo "android toolchain: $BIN"
