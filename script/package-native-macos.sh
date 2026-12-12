#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

out="$PWD/target/native"
archive="$out/ClipBridge.xcarchive"
app="$archive/Products/Applications/ClipBridge.app"
settings=("CURRENT_PROJECT_VERSION=${GITHUB_RUN_NUMBER:-1}")
if [[ -n ${1:-} ]]; then
    [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Expected a numeric version like 1.2.3" >&2; exit 1; }
    settings+=("MARKETING_VERSION=$1")
fi

xcodebuild -quiet -project macOS/ClipBridge.xcodeproj -scheme ClipBridge \
    -configuration Release -destination 'generic/platform=macOS' -archivePath "$archive" \
    ONLY_ACTIVE_ARCH=NO 'ARCHS=arm64 x86_64' "${settings[@]}" archive
arches="$(lipo -archs "$app/Contents/MacOS/ClipBridge")"
echo "ClipBridge architectures: $arches"
[[ " $arches " == *" arm64 "* && " $arches " == *" x86_64 "* ]]
codesign --verify --strict "$app"
if [[ -n ${1:-} ]]; then
    [[ "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" == "$1" ]]
fi
ditto -c -k --sequesterRsrc --keepParent "$app" "$out/ClipBridge-macOS-universal.zip"
