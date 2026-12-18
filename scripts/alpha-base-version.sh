#!/usr/bin/env bash
# The version an alpha build is a prerelease *of*.
#
# The workspace version names the release being worked towards, and is bumped in the commit
# that is deployed. Between a deploy and the next bump the workspace version *is* the one in
# production, and an alpha named after it (`0.9.1-alpha.42`) would sort below that release,
# so no machine on the alpha channel would ever take it. Then the alpha is a prerelease of the
# next patch instead. Production unreachable: the workspace version, which is what it was.
# docs/AUTO_UPDATE.md.
set -euo pipefail
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
live=$(curl -fsS --max-time 10 "${STEEL_PRODUCTION_URL:-https://salg-o.hu}/api/version" 2>/dev/null \
  | sed -n 's/.*"version":"\([^"]*\)".*/\1/p' || true)
if [ "$live" = "$version" ]; then
  IFS=. read -r major minor patch <<< "$version"
  echo "${major}.${minor}.$((patch + 1))"
else
  echo "$version"
fi
