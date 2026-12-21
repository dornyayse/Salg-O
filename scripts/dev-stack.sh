#!/usr/bin/env bash
# Starts the pair a developer needs: the API on :8080 and the frontend on :5174.
#
#   scripts/dev-stack.sh
#
# **Both halves watch their own source.** Vite has always reloaded the frontend on save;
# the API used to be a single `cargo run`, so every change to a format or a route meant
# noticing that the server was stale, stopping the stack and starting it again — and the
# failure mode is not an error but a page that answers with last hour's rules. It runs
# under `bacon` now (`bacon.toml`, the `run-online` job), which rebuilds and restarts it
# on save. Rust has no state-preserving swap like HMR: this is a rebuild and a restart,
# a few seconds incremental, and in-flight connections are dropped across it.
#
# The frontend calls `/api` on its own origin and vite proxies that to the API, which is
# how a reverse proxy fronts a real deployment — so what is exercised here is the same
# shape as production rather than a special case that only works locally.
set -euo pipefail
cd "$(dirname "$0")/.."

# Firebase project the frontend signs into. The two have to agree or every token the
# browser mints is refused by the server as being for somebody else's project.
export FIREBASE_PROJECT_ID="${FIREBASE_PROJECT_ID:-steel-77f4f}"
export STEEL_SUPER_ADMIN_UIDS="${STEEL_SUPER_ADMIN_UIDS:-IAqWUuNxwQMfnYdG2j4vrcvCmry2}"
export STEEL_ONLINE_ADDR="${STEEL_ONLINE_ADDR:-0.0.0.0:8080}"
# steel_online is Redis, always — and it must be one with RedisJSON, which the official
# Redis 8 image has and a distribution's `redis-server` package does not. `docker compose
# up redis` brings up the one this repository expects.
export STEEL_ONLINE_REDIS_URL="${STEEL_ONLINE_REDIS_URL:-redis://127.0.0.1:6379}"
# The report form (`docs/FEEDBACK.md`) files in the real tracker, where a token for it is on
# this machine — as tickets only the team sees, like any other report. Without the file there
# is no route and the form says to write instead.
if [ -z "${YOUTRACK_TOKEN:-}" ] && [ -r "${YOUTRACK_TOKEN_FILE:-$HOME/.steel/youtrack-form-token}" ]; then
  export YOUTRACK_URL="${YOUTRACK_URL:-https://youtrack.salg-o.hu}"
  export YOUTRACK_TOKEN="$(tr -d '[:space:]' < "${YOUTRACK_TOKEN_FILE:-$HOME/.steel/youtrack-form-token}")"
fi
export RUST_LOG="${RUST_LOG:-steel_event=debug,steel_online=debug}"
# The server runs under bacon, whose headless mode keeps its output to itself: without a
# file the test system's server logs were not kept anywhere.
export STEEL_LOG_FILE="${STEEL_LOG_FILE:-/fast/steel-dev/steel_online.log}"
# Organisations' files (docs/ORG_FILES.md): a directory here, a private Azure container in production.
export STEEL_FILES_DIR="${STEEL_FILES_DIR:-/fast/steel-dev/files}"
# The super-admin monitoring page shows production's Redis and container app, asked as the
# signed-in administrator (`steel_event::monitoring`).
export STEEL_MONITOR_FROM="${STEEL_MONITOR_FROM:-https://salg-o.hu}"

# The builds this deployment offers: the alpha channel's rolling files, as production does,
# whose version the server reads off the manifests beside them (steel_event::downloads).
# A path to a file on this machine works too, and is then labelled with this server's own
# version — which is only true of a file built from the same commit.
export STEEL_APP_DOWNLOAD_WINDOWS="${STEEL_APP_DOWNLOAD_WINDOWS:-https://steelupdates.blob.core.windows.net/app/alpha/steel-setup.exe}"
export STEEL_APP_DOWNLOAD_ANDROID="${STEEL_APP_DOWNLOAD_ANDROID:-https://steelupdates.blob.core.windows.net/app/alpha/steel.apk}"
export STEEL_APP_DOWNLOAD_CHANNEL="${STEEL_APP_DOWNLOAD_CHANNEL:-alpha}"
# Published so somebody can check what they downloaded. Nothing computes it on the fly —
# hashing an installer on every page load is not free.
if [ -f "$STEEL_APP_DOWNLOAD_WINDOWS.sha256" ]; then
  export STEEL_APP_DOWNLOAD_WINDOWS_SHA256="$(cut -d' ' -f1 < "$STEEL_APP_DOWNLOAD_WINDOWS.sha256")"
fi

# `--https` serves the frontend over TLS with a self-signed certificate, which the
# browser will warn about once. It exists for one reason: a browser only talks to a
# SPORTident station from a secure context, so the station screen cannot be tested from
# another machine over plain HTTP.
if [ "${1:-}" = "--https" ]; then
  mkdir -p .dev-certs
  if [ ! -f .dev-certs/dev.crt ]; then
    ip=$(hostname -I | awk '{print $1}')
    openssl req -x509 -newkey rsa:2048 -nodes -days 825 \
      -keyout .dev-certs/dev.key -out .dev-certs/dev.crt \
      -subj "/CN=$ip" \
      -addext "subjectAltName=IP:$ip,IP:127.0.0.1,DNS:localhost" >/dev/null 2>&1
    echo "made a self-signed certificate for $ip in .dev-certs (accept the warning once)"
  fi
  export STEEL_DEV_CERT="$PWD/.dev-certs/dev.crt"
  export STEEL_DEV_KEY="$PWD/.dev-certs/dev.key"
fi

# `bacon` where it is installed, a plain run where it is not: a missing dev tool should
# cost the watching, not the stack.
if command -v bacon >/dev/null 2>&1; then
  bacon --headless -j run-online &
else
  echo "bacon is not installed (cargo install bacon) — the API will not restart on save"
  cargo run -p steel_online &
fi
api=$!

# bacon's child is the server, and killing bacon does not always take it with it — which
# leaves :8080 bound and the next start failing to bind, looking like the port is in use
# by something mysterious. So the trap ends the job *and* whatever it left running.
trap 'kill "$api" 2>/dev/null || true; pkill -f "target/debug/steel_online" 2>/dev/null || true' EXIT

cd steel_ui && npm run dev
