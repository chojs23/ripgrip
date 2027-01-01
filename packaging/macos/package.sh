#!/bin/bash
# Makes target/packages/ripgrip-macos-<processor>.dmg, for this kind of Mac or for the
# one that is named: packaging/macos/package.sh [arm64|x86_64]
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
# The program contains the paths of its source, which would tell others the name of the user.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
export CFLAGS="-ffile-prefix-map=$HOME=/build" CXXFLAGS="-ffile-prefix-map=$HOME=/build"

processor=${1:-$(uname -m)}
target=${processor/arm64/aarch64}-apple-darwin
rustup target add "$target"
cargo build --locked --release --target "$target"
version=$(cargo pkgid -p ripgrip-app | sed 's/.*[#@]//')

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
contents=$work/ripgrip.app/Contents
mkdir -p "$contents/MacOS" "$contents/Resources/licenses" target/packages
cp "target/$target/release/ripgrip" "$contents/MacOS/"
cp packaging/macos/icon.icns "$contents/Resources/"
cp LICENSE THIRD_PARTY.md packaging/licenses.html packaging/DuckDB-LICENSE.txt \
  crates/ripgrip-app/assets/*/*-LICENSE.txt "$contents/Resources/licenses/"
sed -e "s/@VERSION@/$version/" -e "s/@MINIMUM@/$MACOSX_DEPLOYMENT_TARGET/" packaging/macos/Info.plist >"$contents/Info.plist"
codesign --force --options runtime --sign "${SIGN_IDENTITY:--}" "$work/ripgrip.app"

# Shows the app next to the folder that it is dragged into.
ln -s /Applications "$work/Applications"
image=target/packages/ripgrip-macos-$processor.dmg
# macOS looks for malware in new programs, and while it does, this can fail with "Resource busy".
for attempt in 1 2 3 4 5; do
  hdiutil create -ov -volname ripgrip -srcfolder "$work" -format UDZO "$image" && break
  ((attempt < 5)) || exit 1
  sleep $((attempt * 5))
done
echo "$image"
