#!/bin/sh
# Redraws crates/brain-app/assets/icon/AppIcon.icns from scripts/icon.swift,
# and AppIcon.png beside it for the README.
set -eu
cd "$(dirname "$0")/.."
SET="$(mktemp -d)/AppIcon.iconset"
swift scripts/icon.swift "$SET"
iconutil --convert icns --output crates/brain-app/assets/icon/AppIcon.icns "$SET"
cp "$SET/icon_256x256@2x.png" crates/brain-app/assets/icon/AppIcon.png
rm -rf "$(dirname "$SET")"
echo crates/brain-app/assets/icon/AppIcon.icns crates/brain-app/assets/icon/AppIcon.png
