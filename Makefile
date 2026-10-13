WIN_TARGET ?= x86_64-pc-windows-gnu

.DEFAULT_GOAL := help
.PHONY: help win mac

help:
	@printf '%s\n' 'make win  Build the Windows tray Release executable' 'make mac  Build the macOS tray Release app bundle'

win:
	cargo build --release --target $(WIN_TARGET) --features tray --locked
	@printf 'Windows executable: target/%s/release/clipbridge.exe\n' '$(WIN_TARGET)'

mac:
	./scripts/package-macos.sh
