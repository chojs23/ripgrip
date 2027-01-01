#!/bin/bash
# Makes packaging/licenses.html and packaging/DuckDB-LICENSE.txt, which every package of the app
# contains: most of the libraries in it may only be passed on together with their copyright and
# licence.
#
# Run it after a change of Cargo.lock. CI does the same and fails if one of them changes.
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

# DuckDB has other libraries inside, and its crate leaves out their licences. So they come from the
# source of the same version, whose number the crate has in its own: 1.20001.0 is for 2.0.1.
number=$(cargo pkgid libduckdb-sys | sed 's/.*[#@]1\.\([0-9]*\)\..*/\1/')
version=$((number / 10000)).$((number / 100 % 100)).$((number % 100))
source=$(echo "$registry"/src/*/"libduckdb-sys-1.$number".*/duckdb.tar.gz)
get() {
  curl --fail --silent --show-error --location --retry 3 "$1"
}
{
  echo "DuckDB $version is part of ripgrip. These are its licence, and those of the libraries and"
  echo "data inside it. Mbed TLS is used under the Apache License."
  algorithms=src/include/duckdb/storage/compression
  libraries=$(tar -tzf "$source" | sed -n 's|^duckdb/\(third_party/[^/]*\)/.*|\1|p' | sort -u)
  for folder in "" $libraries $algorithms/alp/algorithm; do
    # Thrift keeps it one folder further down.
    file=${folder:+$folder/}LICENSE
    file=${file/thrift\/LICENSE/thrift/thrift/LICENSE}
    printf '\n%s\n%s\n\n' "$(printf '=%.0s' {1..80})" "${folder:-DuckDB}"
    get "https://raw.githubusercontent.com/duckdb/duckdb/v$version/$file"
  done
  printf '\n%s\n%s\n\n' "$(printf '=%.0s' {1..80})" "Time zones and sort orders of the Unicode Consortium"
  get https://raw.githubusercontent.com/unicode-org/cldr/release-48/LICENSE
} | sed -e 's/[[:space:]]*$//' >packaging/DuckDB-LICENSE.txt
