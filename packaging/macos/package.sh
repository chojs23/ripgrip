#!/bin/bash
# Makes target/packages/ripgrip-<version>-macos-<processor>.dmg for this kind of Mac.
#
# Without SIGN_IDENTITY the app is only signed for this computer. Others can open it, but
# macOS asks them to allow it in the system settings first. To avoid that, the app needs a
# "Developer ID Application" certificate and has to be notarized by Apple.
set -euo pipefail
cd "$(dirname "$0")/../.."
# The oldest system that Rust supports on Apple processors.
export MACOSX_DEPLOYMENT_TARGET=11.0
# The window about the app shows it.
RIPGRIP_BUILD=${GITHUB_SHA:-$(git rev-parse HEAD)}
export RIPGRIP_BUILD
cargo build --locked --release
version=$(cargo pkgid -p ripgrip-app | sed 's/.*[#@]//')

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
contents=$work/ripgrip.app/Contents
mkdir -p "$contents/MacOS" "$contents/Resources/licenses" target/packages
cp target/release/ripgrip "$contents/MacOS/"
cp packaging/macos/icon.icns "$contents/Resources/"
cp LICENSE THIRD_PARTY.md packaging/licenses.html crates/ripgrip-app/assets/fonts/*-LICENSE.txt \
  "$contents/Resources/licenses/"
sed -e "s/@VERSION@/$version/" -e "s/@MINIMUM@/$MACOSX_DEPLOYMENT_TARGET/" packaging/macos/Info.plist >"$contents/Info.plist"
codesign --force --options runtime --sign "${SIGN_IDENTITY:--}" "$work/ripgrip.app"

# Shows the app next to the folder that it is dragged into.
ln -s /Applications "$work/Applications"
image=target/packages/ripgrip-$version-macos-$(uname -m).dmg
hdiutil create -quiet -ov -volname ripgrip -srcfolder "$work" -format UDZO "$image"
echo "$image"
