#!/bin/sh
set -eu

if [ "$(uname -s)" != Darwin ]; then
    echo "This script packages the macOS app on macOS." >&2
    exit 1
fi

cd "$(dirname "$0")/.."
cargo build --release --features tray --locked

app_bundle="target/release/ClipBridge.app"
mkdir -p "$app_bundle/Contents/MacOS"
cp target/release/clipbridge "$app_bundle/Contents/MacOS/clipbridge"
cat > "$app_bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>clipbridge</string>
<key>CFBundleIdentifier</key><string>dev.kookxiang.clipbridge</string>
<key>CFBundleName</key><string>ClipBridge</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>LSMinimumSystemVersion</key><string>10.15</string>
<key>LSUIElement</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST

/usr/bin/plutil -lint "$app_bundle/Contents/Info.plist"
echo "App bundle: $app_bundle"
