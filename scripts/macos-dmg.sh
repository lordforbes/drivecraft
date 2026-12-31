#!/usr/bin/env bash
# Makes a disk image with DriveCraft.app and a link to /Applications.
#
#   scripts/macos-dmg.sh <path/DriveCraft.app> <dist/DriveCraft-....dmg>
#
# ArtCraft Launcher installs DriveCraft on macOS only from a disk image: it
# copies DriveCraft.app from the root of the image, and checks the Developer
# ID team and the notarization of the app. So make the image after the
# notarization (scripts/notarize.sh does it again).
#
# With MACOS_SIGN_IDENTITY (and optional MACOS_KEYCHAIN), the image gets a
# Developer ID signature too.
set -euo pipefail

app=$1
dmg=$2

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/DriveCraft"
ditto "$app" "$work/DriveCraft/DriveCraft.app"
ln -s /Applications "$work/DriveCraft/Applications"

rm -f "$dmg"
# hdiutil sometimes refuses with "Resource busy" on the CI runners: try again.
for wait in 0 2 4 8 16; do
    sleep "$wait"
    if hdiutil create -quiet -volname DriveCraft -srcfolder "$work/DriveCraft" \
        -fs HFS+ -format UDZO -ov "$dmg"; then
        break
    fi
    rm -f "$dmg"
done
if [ ! -f "$dmg" ]; then
    echo "hdiutil could not make $dmg." >&2
    exit 1
fi

identity="${MACOS_SIGN_IDENTITY:-}"
if [ -n "$identity" ]; then
    sign=(codesign --force --timestamp --sign "$identity")
    if [ -n "${MACOS_KEYCHAIN:-}" ]; then
        sign+=(--keychain "$MACOS_KEYCHAIN")
    fi
    "${sign[@]}" "$dmg"
    codesign --verify --strict "$dmg"
fi
echo "$dmg"
