#!/usr/bin/env bash
# Run the Tauri app (steel_app) on a headless Linux box and stream its window to
# a browser via a virtual X display + VNC + noVNC.
#
#   View from any browser:  http://<this-host>:${WEB_PORT:-6080}/vnc.html
#
# Pipeline: Xvfb (virtual display :99) -> openbox (WM) -> x11vnc (:5900)
#           -> websockify/noVNC (:6080 web) ; the app renders with software GL.
#
# SECURITY: x11vnc runs with -nopw (no password). Do NOT expose these ports to an
# untrusted network. Prefer an SSH tunnel from your Windows machine:
#   ssh -L 6080:localhost:6080 user@<this-host>
#   then browse http://localhost:6080/vnc.html
set -uo pipefail

# Toolchains (this script may run with a minimal PATH).
# shellcheck disable=SC1091
. "$HOME/.cargo/env" 2>/dev/null || true
export PATH="$HOME/.cargo/bin:$(npm config get prefix 2>/dev/null)/bin:$PATH"

# Headless software-rendering env for WebKitGTK.
export DISPLAY=":99"
export LIBGL_ALWAYS_SOFTWARE=1
export GALLIUM_DRIVER=llvmpipe
export WEBKIT_DISABLE_COMPOSITING_MODE=1
export WEBKIT_DISABLE_DMABUF_RENDERER=1

GEOM="${GEOM:-1280x800x24}"
VNC_PORT="${VNC_PORT:-5900}"
WEB_PORT="${WEB_PORT:-6080}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"

log() { echo "[stream] $*"; }

cleanup() {
  log "shutting down"
  pkill -f "Xvfb :99"               2>/dev/null || true
  pkill x11vnc                      2>/dev/null || true
  pkill -f "websockify.*${WEB_PORT}" 2>/dev/null || true
  pkill openbox                     2>/dev/null || true
}
trap cleanup EXIT INT TERM

cleanup
sleep 1

log "Xvfb on ${DISPLAY} (${GEOM})"
Xvfb :99 -screen 0 "${GEOM}" -ac +extension GLX +render -noreset >/tmp/xvfb.log 2>&1 &
sleep 2
log "openbox window manager"
openbox >/tmp/openbox.log 2>&1 &
sleep 1
log "x11vnc on :${VNC_PORT}"
x11vnc -display :99 -nopw -forever -shared -rfbport "${VNC_PORT}" >/tmp/x11vnc.log 2>&1 &
sleep 1
log "noVNC on :${WEB_PORT}  ->  http://<host>:${WEB_PORT}/vnc.html"
websockify --web /usr/share/novnc "${WEB_PORT}" "localhost:${VNC_PORT}" >/tmp/novnc.log 2>&1 &
sleep 2

log "launching 'tauri dev' (first build compiles WebKit bindings — slow)"
cd "${REPO}/steel_app"
dbus-run-session -- tauri dev
