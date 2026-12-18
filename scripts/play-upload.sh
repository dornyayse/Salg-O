#!/usr/bin/env bash
# Uploads a signed Android App Bundle to one Google Play track. docs/GOOGLE_PLAY.md.
#
#   PLAY_SERVICE_ACCOUNT_JSON=<key json> scripts/play-upload.sh <bundle.aab> <track> <release name>
#
# Optional: PLAY_PACKAGE (default hu.dornyayse.steel), PLAY_RELEASE_STATUS (default
# `completed`; `draft` until the app's first release has been sent through the console),
# PLAY_NOTES_HU / PLAY_NOTES_EN (release notes, 500 characters each).
#
# The Android Publisher API by hand — an edit, the bundle, the track, a commit — rather than a
# third-party action: four requests are not worth a dependency that would hold the key, and the
# access token is minted here with openssl so nothing else sees it either. The key's only power
# is what Play Console grants its service account: releasing this one app.
set -euo pipefail

aab=${1:?bundle}
track=${2:?track}
name=${3:?release name}
package=${PLAY_PACKAGE:-hu.dornyayse.steel}
status=${PLAY_RELEASE_STATUS:-completed}
api=https://androidpublisher.googleapis.com/androidpublisher/v3/applications/$package
upload=https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications/$package

[ -f "$aab" ] || { echo "no bundle at $aab" >&2; exit 1; }
[ -n "${PLAY_SERVICE_ACCOUNT_JSON:-}" ] || { echo "PLAY_SERVICE_ACCOUNT_JSON is not set" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 077
printf '%s' "$PLAY_SERVICE_ACCOUNT_JSON" > "$work/key.json"
jq -r .private_key "$work/key.json" > "$work/key.pem"
email=$(jq -r .client_email "$work/key.json")
token_uri=$(jq -r '.token_uri // "https://oauth2.googleapis.com/token"' "$work/key.json")

# A JWT signed with the service account's key, exchanged for an hour's access token.
b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
now=$(date +%s)
header=$(printf '{"alg":"RS256","typ":"JWT"}' | b64url)
claims=$(jq -cn --arg iss "$email" --arg aud "$token_uri" --argjson iat "$now" \
  '{iss:$iss, scope:"https://www.googleapis.com/auth/androidpublisher", aud:$aud, iat:$iat, exp:($iat+3600)}' | b64url)
signature=$(printf '%s.%s' "$header" "$claims" | openssl dgst -sha256 -sign "$work/key.pem" | b64url)
token=$(curl -fsS "$token_uri" \
  --data-urlencode grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer \
  --data-urlencode "assertion=$header.$claims.$signature" | jq -r .access_token)
[ -n "$token" ] && [ "$token" != null ] || { echo "Google gave no access token" >&2; exit 1; }
auth=(-H "Authorization: Bearer $token")

# Google's answer is printed on failure: it says exactly what is wrong (a version code used
# before, a package that is not this account's, a draft app), and nothing else would.
call() {
  local out code
  out=$(curl -sS -w '\n%{http_code}' "$@")
  code=${out##*$'\n'}
  out=${out%$'\n'*}
  if [ "${code:0:1}" != 2 ]; then echo "Google Play refused ($code): $out" >&2; return 1; fi
  printf '%s' "$out"
}

edit=$(call -X POST "${auth[@]}" -H 'Content-Type: application/json' -d '{}' "$api/edits" | jq -r .id)
echo "edit $edit"

code=$(call -X POST "${auth[@]}" -H 'Content-Type: application/octet-stream' \
  --data-binary "@$aab" "$upload/edits/$edit/bundles?uploadType=media" | jq -r .versionCode)
echo "uploaded version code $code"

release=$(jq -cn --arg track "$track" --arg name "$name" --arg status "$status" --arg code "$code" \
  --arg hu "${PLAY_NOTES_HU:-}" --arg en "${PLAY_NOTES_EN:-}" '
  {track: $track, releases: [{name: $name, status: $status, versionCodes: [$code],
    releaseNotes: ([{language: "hu-HU", text: $hu}, {language: "en-GB", text: $en}]
                   | map(select(.text != "")))}]}')
call -X PUT "${auth[@]}" -H 'Content-Type: application/json' -d "$release" \
  "$api/edits/$edit/tracks/$track" > /dev/null
echo "assigned to $track ($status)"

call -X POST "${auth[@]}" "$api/edits/$edit:commit" > /dev/null
echo "committed: $name is on $track"
