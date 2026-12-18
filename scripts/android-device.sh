#!/usr/bin/env bash
# Driving a real Android phone on this network, for testing the APK.
#
#   scripts/android-device.sh devices             who is plugged in or paired
#   scripts/android-device.sh pair <ip:port> <code>   pair over wifi (Android 11+)
#   scripts/android-device.sh pair-again [ip]     reconnect a phone already paired
#   scripts/android-device.sh wifi                move a cabled connection onto the wifi
#   scripts/android-device.sh install [apk]       install or replace the app
#   scripts/android-device.sh run                 start it
#   scripts/android-device.sh log                 its own log lines, and nothing else
#   scripts/android-device.sh inspect             attach a desktop browser to its webview
#   scripts/android-device.sh venue               the address to open in the phone's browser
#   scripts/android-device.sh uninstall           remove it
#
# # The two surfaces a phone can be, and why they are not the same test
#
# The **APK** is a cloud client. It carries the APP bundle inside a webview with no machine
# behind it — no server, no database, no lease, no station — so `environment()` answers
# ONLINE and it talks to the deployment like any browser would. That is why it offers "Super
# admin" (the deployment's own administration, which it can reach) and not "Local network"
# (there is no machine here to have a network). Both are asserted by
# `steel_ui/scripts/check-environments.mjs`.
#
# The **venue surface** is the same phone's ordinary browser pointed at a steel_app across
# the wifi — `venue` below prints that address. That one *is* talking to a machine, and is
# where the station, the outbox and the race passphrase live. Testing one proves nothing
# about the other, which is the whole reason `docs/FRONTEND_ENVIRONMENTS.md` exists.
set -euo pipefail
cd "$(dirname "$0")/.."

PACKAGE="hu.dornyayse.steel"

# adb is not on the PATH on a machine that has only ever built the app in CI, and it lives
# somewhere different on each platform. Looked for rather than demanded, so the message when
# it is missing says what to install instead of "command not found".
find_adb() {
  if command -v adb >/dev/null 2>&1; then command -v adb; return; fi
  for candidate in \
    "${ANDROID_HOME:-}/platform-tools/adb" \
    "${ANDROID_HOME:-}/platform-tools/adb.exe" \
    "${ANDROID_SDK_ROOT:-}/platform-tools/adb" \
    "${LOCALAPPDATA:-}/Android/Sdk/platform-tools/adb.exe" \
    "$HOME/Android/Sdk/platform-tools/adb" \
    "$HOME/Library/Android/sdk/platform-tools/adb"; do
    [ -n "$candidate" ] && [ -x "$candidate" ] && { echo "$candidate"; return; }
  done
  return 1
}

# Looked up lazily. `venue` is about this machine and the phone's own browser, so it needs
# no adb at all — and refusing to print an address because a debugging tool is missing would
# be the script getting in the way of the simpler of the two tests.
require_adb() {
  [ -n "${ADB-}" ] && return 0
  ADB=$(find_adb || true)
  [ -n "$ADB" ] && return 0
  cat >&2 <<'MISSING'
adb was not found.

It comes in Android's "platform-tools", which is a ~10 MB download on its own — the whole
SDK is not needed to talk to a phone:

  https://developer.android.com/tools/releases/platform-tools

Unzip it anywhere and either put it on PATH or set ANDROID_HOME to its parent, then run this
again. Nothing else here needs installing: the APK is built in CI
(.github/workflows/build-android.yml) or by scripts/build-android.sh on a machine with the
full SDK.
MISSING
  exit 1
}

# One device is the ordinary case; several means saying which, and none is the usual
# mistake — a phone plugged in with USB debugging still switched off looks like no phone.
transports() { "$ADB" devices | tr -d '\r' | awk 'NR>1 && $2=="device" {print $1}'; }

# **One phone can be several entries.** Wireless debugging advertises itself over mDNS *and*
# answers on its address, so a phone that was paired and then connected by hand appears
# twice — same hardware, two transports. Counting lines calls that "several devices" and
# refuses to do anything, which is a script inventing a problem. So the entries are resolved
# to the hardware serial the phone reports, and it is only really several devices when those
# differ.
one_device() {
  local entry serial seen="" chosen=""
  for entry in $(transports); do
    serial=$("$ADB" -s "$entry" shell getprop ro.serialno 2>/dev/null | tr -d '\r\n')
    [ -n "$serial" ] || serial="$entry"
    case " $seen " in
      *" $serial "*) continue ;;
    esac
    seen="$seen $serial"
    [ -n "$chosen" ] || chosen="$entry"
  done
  # shellcheck disable=SC2086
  set -- $seen
  echo "$# $chosen"
}

require_device() {
  require_adb
  local n
  read -r n ANDROID_SERIAL <<EOF
$(one_device)
EOF
  # Every later adb call goes to the one that was chosen, so a second transport for the same
  # phone cannot make the install and the log land on different entries.
  export ANDROID_SERIAL
  if [ "$n" = "0" ]; then
    echo "no phone is connected." >&2
    "$ADB" devices -l >&2
    cat >&2 <<'NODEVICE'

If it is plugged in and still not here:
  * Settings -> About phone -> tap "Build number" seven times, then
    Settings -> Developer options -> USB debugging.
  * The phone shows a dialog asking whether to trust this computer — it has to be accepted,
    and it appears only while the screen is unlocked.
  * "unauthorized" in the list above means that dialog was refused or missed.
NODEVICE
    exit 1
  fi
  if [ "$n" != "1" ]; then
    echo "several devices are connected; set ANDROID_SERIAL to the one you mean:" >&2
    "$ADB" devices -l >&2
    exit 1
  fi
}

# Android 11 and later: wireless debugging is paired from the phone, which shows a six-digit
# code and a port that is **not** the port adb then connects on. Both are needed, in that
# order, and the code expires while you are reading this — which is why it is a subcommand
# rather than a paragraph of instructions.
pair_with_phone() {
  require_adb
  local addr="${1:-}" code="${2:-}"
  if [ -z "$addr" ] || [ -z "$code" ]; then
    cat >&2 <<'HOWTO'
usage: android-device.sh pair <ip:port> <code>

On the phone: Settings -> Developer options -> Wireless debugging -> "Pair device with
pairing code". It shows an address and a six-digit code; both are on that screen, and the
code is only good for a minute or so.

The pairing port is not the port adb talks on afterwards — this finds the real one over
mDNS once pairing succeeds, so there is nothing further to copy across.
HOWTO
    exit 1
  fi
  "$ADB" pair "$addr" "$code"
  # The connect port is advertised separately; asking for it beats making somebody read a
  # second number off the phone while the first screen is still open.
  local host connect
  host="${addr%%:*}"
  connect=$("$ADB" mdns services 2>/dev/null | tr -d '\r' \
    | awk -v h="$host" '$2=="_adb-tls-connect._tcp" && index($3, h ":")==1 {print $3}' | head -1)
  if [ -z "$connect" ]; then
    echo "paired, but the phone is not advertising its connect port yet." >&2
    echo "Give it a moment and run: $0 pair-again $host" >&2
    exit 1
  fi
  "$ADB" connect "$connect"
}

newest_apk() {
  ls -t dist/*android*.apk 2>/dev/null | head -1
}

case "${1:-devices}" in
  devices)
    require_adb
    "$ADB" devices -l
    echo
    echo "adb: $ADB"
    ;;

  pair)
    pair_with_phone "${2:-}" "${3:-}"
    ;;

  # Pairing survives a reboot; the connection does not. This re-finds the phone without
  # going back to the pairing screen for a code it no longer needs.
  pair-again)
    require_adb
    host="${2:-}"
    found=$("$ADB" mdns services 2>/dev/null | tr -d '\r' \
      | awk -v h="$host" '$2=="_adb-tls-connect._tcp" && (h=="" || index($3, h ":")==1) {print $3}' | head -1)
    [ -n "$found" ] || {
      echo "no paired phone is advertising itself. Wireless debugging has to be switched on" >&2
      echo "(it turns itself off on some phones), and this machine has to be on the same wifi." >&2
      exit 1
    }
    "$ADB" connect "$found"
    ;;

  # The legacy path, for a phone connected by cable. Android 11 and later would rather be
  # paired — see `pair` — but this still works and needs no code.
  wifi)
    require_device
    "$ADB" tcpip 5555 >/dev/null
    sleep 2
    ip=$("$ADB" shell ip route 2>/dev/null | awk '/wlan0/ {for (i=1;i<=NF;i++) if ($i=="src") print $(i+1)}' | head -1)
    [ -n "$ip" ] || { echo "the phone reported no wifi address; is it on the wifi?" >&2; exit 1; }
    echo "connecting to $ip:5555 — the cable can come out after this"
    "$ADB" connect "$ip:5555"
    ;;

  install)
    require_device
    apk="${2:-$(newest_apk)}"
    [ -n "$apk" ] && [ -f "$apk" ] || {
      echo "no APK given and none in dist/. Build one with scripts/build-android.sh, or" >&2
      echo "download the artifact from the build-android workflow." >&2
      exit 1
    }
    echo "installing $apk"
    # `-r` replaces in place so the app's data survives; `-d` allows going back to an older
    # build, which is what testing a fix against the previous one means.
    "$ADB" install -r -d "$apk"
    ;;

  run)
    require_device
    "$ADB" shell monkey -p "$PACKAGE" -c android.intent.category.LAUNCHER 1 >/dev/null
    echo "started $PACKAGE"
    ;;

  # Filtered to this app's own process. An unfiltered logcat on a modern phone is thousands
  # of lines a minute from everything else, in which the one line that matters is invisible.
  log)
    require_device
    pid=$("$ADB" shell pidof "$PACKAGE" 2>/dev/null | tr -d '\r' | awk '{print $1}')
    if [ -z "$pid" ]; then
      echo "$PACKAGE is not running — start it with: $0 run" >&2
      exit 1
    fi
    echo "following $PACKAGE (pid $pid); ctrl-c to stop"
    "$ADB" logcat --pid="$pid"
    ;;

  inspect)
    require_device
    cat <<INSPECT
Open this on the desktop, with the phone connected and the app running:

  chrome://inspect/#devices

The app's webview appears there and gets the ordinary devtools — console, network, the lot.

**A release APK will not appear.** Its webview is not debuggable, which is deliberate for
something handed to a venue. Build a debug one for this:

  cargo tauri android build --apk --debug

and install that instead. It is far larger (hundreds of MB, every architecture) and is for
this and nothing else.
INSPECT
    ;;

  # The other surface: the phone's own browser, pointed at a steel_app across the wifi.
  venue)
    port="${STEEL_APP_PORT:-1421}"
    ip=""
    # **Asked of the routing table, not of the interface list.** Listing addresses and
    # taking the first picks whatever the OS happens to enumerate first — a docker bridge,
    # a VPN, or, on this machine, a Tailscale address in 100.64/10 that no phone on the
    # wifi can reach. This asks the one question with a right answer: which of this
    # machine's addresses would it use to reach somewhere else. Same question
    # `steel_event::http::lan_address` asks, for the same reason.
    if command -v powershell >/dev/null 2>&1; then
      ip=$(powershell -NoProfile -Command \
        "(Find-NetRoute -RemoteIPAddress 1.1.1.1 -ErrorAction SilentlyContinue | Select-Object -First 1).IPAddress" \
        2>/dev/null | tr -d '\r' | head -1)
    fi
    if [ -z "$ip" ] && command -v ip >/dev/null 2>&1; then
      ip=$(ip route get 1.1.1.1 2>/dev/null | awk '{for (i=1;i<=NF;i++) if ($i=="src") print $(i+1)}' | head -1)
    fi
    # A VPN answers that question with its own address, which is right for reaching the
    # internet and wrong for a phone in the same room. Said rather than silently corrected:
    # only the person standing here knows which network the phone is on.
    case "$ip" in
      100.6[4-9].*|100.[7-9][0-9].*|100.1[01][0-9].*|100.12[0-7].*)
        echo "note: $ip is a VPN address (Tailscale or similar) — a phone on the venue's" >&2
        echo "wifi will not reach it. Turn the VPN off, or pass the wifi address by hand." >&2
        ;;
    esac
    [ -n "$ip" ] || { echo "could not work out this machine's address on the network" >&2; exit 1; }

    url="http://$ip:$port"
    echo "open this in the phone's browser: $url"
    if command -v curl >/dev/null 2>&1; then
      if curl -s --max-time 3 "$url/api/version" >/dev/null 2>&1; then
        echo "and it is answering: $(curl -s --max-time 3 "$url/api/version")"
      else
        cat >&2 <<UNREACHABLE

Nothing answered there. Either steel_app is not running, or it is bound to loopback only —
STEEL_APP_ADDR=127.0.0.1:1421 keeps it to this machine, which is right for development and
wrong for this. Start it without that, or with 0.0.0.0:1421, and note that Windows will ask
about the firewall the first time.
UNREACHABLE
      fi
    fi
    ;;

  uninstall)
    require_device
    "$ADB" uninstall "$PACKAGE"
    ;;

  *)
    sed -n '2,28p' "$0"
    exit 1
    ;;
esac
