#!/bin/bash
# Makes packaging/licenses.html, which every package of the app contains: most of the
# libraries in it may only be passed on together with their copyright and licence.
#
# Run it after a change of Cargo.lock. CI does the same and fails if the page changes.
set -euo pipefail
cd "$(dirname "$0")/.."

# It comes from the internet and runs here, so nothing else than exactly the checked version
# is accepted.
case $(uname -sm) in
"Darwin arm64")
  tool=cargo-about-0.9.3-aarch64-apple-darwin
  checksum=45520df8680978a6e7c4023ace0e3f311c73efc208cd68e5a7f4ed4822fa0349
  ;;
"Linux x86_64")
  tool=cargo-about-0.9.3-x86_64-unknown-linux-musl
  checksum=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4
  ;;
*)
  echo "No cargo-about is known for $(uname -sm)." >&2
  exit 1
  ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl --fail --silent --show-error --location --output "$work/tool.tar.gz" \
  "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$tool.tar.gz"
echo "$checksum  $work/tool.tar.gz" | shasum -a 256 --check --quiet
tar -xzf "$work/tool.tar.gz" -C "$work"

# cargo-about skips all files that a .gitignore in a folder above excludes. It does not report
# that, but takes standard texts without any copyright instead. A home folder that is kept in
# git can have such rules. So the libraries are unpacked again in a folder of their own.
cargo fetch --locked
registry=${CARGO_HOME:-$HOME/.cargo}/registry
mkdir -p "$work/cargo/registry"
ln -s "$registry/cache" "$registry/index" "$work/cargo/registry/"
CARGO_HOME=$work/cargo "$work/$tool/cargo-about" generate --locked --workspace --fail \
  --config packaging/licenses/about.toml --output-file packaging/licenses.html \
  packaging/licenses/page.hbs
