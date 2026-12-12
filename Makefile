WIN_TARGET ?= x86_64-pc-windows-gnu

.DEFAULT_GOAL := help
.PHONY: help win mac mac-native mac-native-test

help:
	@printf '%s\n' 'make mac-native       Build the native Swift macOS app' 'make mac-native-test  Run the native macOS tests'
	@printf '%s\n' 'make win  Build the Windows tray Release executable' 'make mac  Build the macOS tray Release app bundle'

mac-native:
	./script/build_and_run.sh --release

mac-native-test:
	xcodebuild -project macOS/ClipBridge.xcodeproj -scheme ClipBridge -destination "platform=macOS,arch=$$(uname -m)" test

win:
	cargo build --release --target $(WIN_TARGET) --features tray --locked
	@printf 'Windows executable: target/%s/release/clipbridge.exe\n' '$(WIN_TARGET)'

mac:
	./scripts/package-macos.sh
