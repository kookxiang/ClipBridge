#!/usr/bin/env bash
set -euo pipefail

: "${APPLE_SIGNING_IDENTITY:?Missing Developer ID Application identity}"
: "${APPLE_TEAM_ID:?Missing Apple team ID}"
: "${APPLE_DEVELOPER_APP_USERNAME:?Missing Apple Account}"
: "${APPLE_DEVELOPER_APP_PASSWORD:?Missing app-specific password}"

input="${1:?Expected an unsigned release ZIP}"
output="${2:?Expected the final release ZIP path}"
work="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/clipbridge-notary.XXXXXXXX")"
app="$work/ClipBridge.app"
ditto -x -k "$input" "$work"
test -f "$app/Contents/MacOS/ClipBridge"

# This app has no nested code. Hardened Runtime and a secure timestamp are
# required for Developer ID distribution, even when Xcode archived ad hoc.
codesign --force --sign "$APPLE_SIGNING_IDENTITY" --options runtime --timestamp "$app"
codesign --verify --deep --strict --verbose=2 "$app"
details="$(codesign -dvvv "$app" 2>&1)"
grep -Fxq "Authority=$APPLE_SIGNING_IDENTITY" <<< "$details"
grep -Fxq "TeamIdentifier=$APPLE_TEAM_ID" <<< "$details"
grep -Eq '^Timestamp=.+' <<< "$details"
grep -Eq '^CodeDirectory .*flags=.*runtime' <<< "$details"

ditto -c -k --sequesterRsrc --keepParent "$app" "$work/submission.zip"
auth=(--apple-id "$APPLE_DEVELOPER_APP_USERNAME" --password "$APPLE_DEVELOPER_APP_PASSWORD" --team-id "$APPLE_TEAM_ID")
result="$work/result.json"
rc=0
xcrun notarytool submit "$work/submission.zip" "${auth[@]}" --wait --timeout 25m --output-format json > "$result" || rc=$?
status="$(jq -r '.status // empty' "$result" || true)"
id="$(jq -r '.id // empty' "$result" || true)"
echo "Apple notarization submission ${id:-unknown}, status ${status:-unknown}"
if [[ "$rc" != 0 || "$status" != Accepted ]]; then
    if [[ -n "$id" ]]; then
        xcrun notarytool log "$id" "${auth[@]}" || true
    fi
    exit 1
fi

xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=2 "$app"
mkdir -p "$(dirname "$output")"
ditto -c -k --sequesterRsrc --keepParent "$app" "$output"
ditto -x -k "$output" "$work/verify"
codesign --verify --deep --strict "$work/verify/ClipBridge.app"
xcrun stapler validate "$work/verify/ClipBridge.app"
