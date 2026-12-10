#!/bin/sh
# Redraws crates/brain-app/assets/icon/AppIcon.icns from scripts/icon.swift.
set -eu
cd "$(dirname "$0")/.."
SET="$(mktemp -d)/AppIcon.iconset"
swift scripts/icon.swift "$SET"
iconutil --convert icns --output crates/brain-app/assets/icon/AppIcon.icns "$SET"
rm -rf "$(dirname "$SET")"
echo crates/brain-app/assets/icon/AppIcon.icns
