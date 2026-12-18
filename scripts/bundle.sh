#!/bin/sh
# Builds target/Brainstorm.app around the brain-app binary, with brain-mcp beside it.
set -eu
cd "$(dirname "$0")/.."
PROFILE="${1:-release}"
if [ "$PROFILE" = release ]; then cargo build -p brain-app -p brain-mcp --release; else cargo build -p brain-app -p brain-mcp; fi
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/brain-app/Cargo.toml | head -n 1)
[ -n "$VERSION" ] || { echo "no version in crates/brain-app/Cargo.toml" >&2; exit 1; }
APP=target/Brainstorm.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "target/$PROFILE/brain-app" "$APP/Contents/MacOS/Brainstorm"
cp "target/$PROFILE/brain-mcp" "$APP/Contents/MacOS/brain-mcp"
mkdir -p "$APP/Contents/Resources/fonts"
find crates/brain-app/assets/fonts \( -name '*.otf' -o -name '*.ttf' \) -exec cp {} "$APP/Contents/Resources/fonts/" \;
cp crates/brain-app/assets/fonts/OFL.txt "$APP/Contents/Resources/fonts/"
cp crates/brain-app/assets/icon/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
# 12.0 is the floor gpui compiles its Metal shaders for.
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Brainstorm</string>
<key>CFBundleIdentifier</key><string>dev.brainstorm.app</string>
<key>CFBundleExecutable</key><string>Brainstorm</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>$VERSION</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
# Ad-hoc: there is no Developer ID, and an unsigned arm64 binary will not run at all.
codesign --force --deep --sign - "$APP"
echo "$APP"
