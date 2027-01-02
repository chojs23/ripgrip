#!/bin/bash
# Signs the draft that release.yml has made, so that the app accepts it as an update:
#
#   packaging/sign-release.sh v0.1.0 <private key>
#
# `ssh-keygen` asks for the passphrase of the key. The release still is a draft afterwards.
set -euo pipefail
cd "$(dirname "$0")/.."
tag=$1
key=$2

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --dir "$work/packages"
packaging/update-feed.py "${tag#v}" "$work/packages" "$key"

# With another key than the one in the app, nobody could install the update.
packaging/check-feed.sh "$work/packages/update.json"

gh release upload "$tag" "$work/packages/update.json" --clobber
echo "To publish it: gh release edit $tag --draft=false --latest"
echo "Homebrew gets it then from .github/workflows/homebrew.yml"
