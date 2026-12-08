#!/bin/sh
# Builds target/Brainstorm.app around the brain-app binary.
set -eu
cd "$(dirname "$0")/.."
PROFILE="${1:-release}"
if [ "$PROFILE" = release ]; then cargo build -p brain-app --release; else cargo build -p brain-app; fi
APP=target/Brainstorm.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "target/$PROFILE/brain-app" "$APP/Contents/MacOS/Brainstorm"
mkdir -p "$APP/Contents/Resources/fonts"
find crates/brain-app/assets/fonts \( -name '*.otf' -o -name '*.ttf' \) -exec cp {} "$APP/Contents/Resources/fonts/" \;
cp crates/brain-app/assets/icon/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Brainstorm</string>
<key>CFBundleIdentifier</key><string>dev.brainstorm.app</string>
<key>CFBundleExecutable</key><string>Brainstorm</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleVersion</key><string>0.1.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
echo "$APP"
