WIN_TARGET ?= x86_64-pc-windows-gnu

.DEFAULT_GOAL := help
.PHONY: help win mac mac-native mac-native-test win-native win-native-test win-native-check

help:
	@printf '%s\n' 'make win-native       Build WinUI 3 on Windows' 'make win-native-test  Test C++ and Swift interoperability on macOS' 'make win-native-check Cross-link Windows core and resources on macOS'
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

NATIVE = target/native
WIN = $(NATIVE)/windows-check
SODIUM = $(NATIVE)/deps/$(1)-1.0.22
WIN_TOOLCHAIN ?= x86_64-w64-mingw32

win-native:
	powershell.exe -NoProfile -File script/build-windows.ps1

win-native-check:
	./script/windows-deps.sh win64
	mkdir -p $(WIN)
	$(WIN_TOOLCHAIN)-windres -I Windows Windows/app.rc $(WIN)/app.o
	$(WIN_TOOLCHAIN)-g++ -std=c++20 -O2 -Wall -Wextra -shared -static -s -Wl,--no-undefined \
		-DUNICODE -D_UNICODE -DWIN32_LEAN_AND_MEAN -DNOMINMAX -D_WIN32_WINNT=0x0a00 -DSODIUM_STATIC \
		-I$(call SODIUM,win64)/include $(filter-out Windows/app.cpp,$(wildcard Windows/*.cpp)) $(WIN)/app.o $(call SODIUM,win64)/lib/libsodium.a \
		-lws2_32 -ldnsapi -lcrypt32 -lole32 -lwindowscodecs -luuid -lcomctl32 -lgdi32 -o $(WIN)/core-check.dll
	@printf '%s\n' 'Windows backend and XAML resources linked. The WinUI host requires Windows MSBuild.'

win-native-test:
	./script/windows-deps.sh host
	$(CXX) -std=c++20 -Wall -Wextra -I$(call SODIUM,host)/include Windows/tests/interop.cpp \
		$(call SODIUM,host)/lib/libsodium.a -o $(NATIVE)/cpp-peer
	swiftc macOS/Core/Devices.swift macOS/Core/Link.swift macOS/Core/Wire.swift macOS/Core/Identity.swift macOS/Core/Clip.swift Windows/tests/Interop.swift -o $(NATIVE)/swift-peer
	$(NATIVE)/swift-peer $(NATIVE)/cpp-peer
