#!/usr/bin/env bash
# Builds the Windows installer for steel_app, from Linux.
#
#   scripts/build-windows.sh
#   -> target/x86_64-pc-windows-msvc/release/bundle/nsis/steel_<version>_x64-setup.exe
#
# NSIS rather than MSI: the MSI bundler is WiX, which only runs on Windows (or under
# wine). NSIS produces an ordinary Windows installer that cross-builds cleanly, so this
# is the artifact to ship until there is a Windows machine or runner to build on.
#
# What has to be installed, once:
#
#   rustup target add x86_64-pc-windows-msvc
#   cargo install cargo-xwin tauri-cli --locked
#   apt-get install -y clang lld nsis        # or your distribution's equivalents
#   ln -s /usr/bin/clang /usr/bin/clang-cl   # cc-rs looks for it by that name
#
# cargo-xwin downloads the Microsoft CRT and Windows SDK headers on first use and caches
# them (~1 GB, under ~/.cache/cargo-xwin), so the first build is much slower than the
# rest.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-pc-windows-msvc

for tool in cargo-xwin clang-cl makensis; do
  command -v "$tool" >/dev/null || {
    echo "missing $tool — see the notes at the top of this script" >&2
    exit 1
  }
done

# The frontend is embedded in the binary by rust-embed, so it has to exist before the
# Rust build starts. `tauri build` runs `beforeBuildCommand` itself — in the frontend
# directory, not at the repo root — and this is only here to fail early with a clear
# message rather than deep inside a cross-compile.
[ -d steel_ui/node_modules ] || (cd steel_ui && npm ci)

# `--debug` produces the same installer from a debug build, whose binary keeps the
# console subsystem — see the attribute at the top of steel_app/src/main.rs. That console
# is the only place a Windows machine shows the app's own log, so it is the build to hand
# somebody who is diagnosing a race rather than running one.
cargo tauri build --runner cargo-xwin --target "$target" --bundles nsis "$@"

profile=release
for arg in "$@"; do [ "$arg" = "--debug" ] && profile=debug; done
installer=$(find "target/$target/$profile/bundle/nsis" -name '*-setup.exe' | head -1)
echo
echo "installer: $installer"
echo "point the download route at it with:"
echo "  export STEEL_APP_DOWNLOAD_WINDOWS=$PWD/$installer"
