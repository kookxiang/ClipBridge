#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mode="${1:-run}"
config=Debug
case "$mode" in
    --release) config=Release ;;
    run|--verify|--logs|--telemetry|--debug) ;;
    *) echo "Usage: $0 [--release|--verify|--logs|--telemetry|--debug]" >&2; exit 2 ;;
esac

options=(-project macOS/ClipBridge.xcodeproj -scheme ClipBridge -configuration "$config" -destination "platform=macOS,arch=$(uname -m)")
products="$(xcodebuild "${options[@]}" -showBuildSettings | awk '/^    TARGET_BUILD_DIR = / {sub(/^    TARGET_BUILD_DIR = /,""); if (!seen++) print}' )"
test -n "$products"
app="$products/ClipBridge.app"
exe="$app/Contents/MacOS/ClipBridge"
running() {
    pgrep -x ClipBridge | while read -r pid; do
        command="$(ps -p "$pid" -o command=)" || continue
        if [[ "$command" == "$exe" || "$command" == "$exe "* ]]; then echo "$pid"; fi
    done
}
if [[ "$mode" != --release ]]; then
    for pid in $(running); do
        kill -TERM "$pid"
    done
fi
xcodebuild "${options[@]}" build -quiet
if [[ "$mode" == --release ]]; then
    mkdir -p target/native
    ditto "$app" target/native/ClipBridge.app
    echo "Built target/native/ClipBridge.app"
    exit
fi
if [[ "$mode" == --debug ]]; then
    exec lldb -- "$exe"
elif [[ "$mode" == --verify ]]; then
    open -n "$app" --args --verify-ui
    sleep 2
    pid="$(running)"
    test -n "$pid"
    echo "ClipBridge UI launched (PID $pid)"
    exit
fi
open -n "$app"
case "$mode" in
    --logs) /usr/bin/log stream --info --style compact --predicate 'process == "ClipBridge"' ;;
    --telemetry) /usr/bin/log stream --info --style compact --predicate 'subsystem == "dev.kookxiang.clipbridge.native"' ;;
esac
