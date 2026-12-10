#!/bin/sh
# Builds target/Brainstorm-<version>.dmg: the release app and a link to /Applications.
set -eu
cd "$(dirname "$0")/.."
APP=$(scripts/bundle.sh release)
VERSION=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist")
DMG="target/Brainstorm-$VERSION.dmg"
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
ditto "$APP" "$STAGE/Brainstorm.app"
ln -s /Applications "$STAGE/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname Brainstorm -srcfolder "$STAGE" -format UDZO "$DMG"
echo "$DMG"
