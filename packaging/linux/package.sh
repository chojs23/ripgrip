#!/bin/bash
# Makes a .deb for Debian and Ubuntu, and an AppImage for all other distributions, in
# target/packages.
#
# Both only start on systems that are as new as the one they are made on. So CI runs this on
# an old Ubuntu. It needs `dpkg-dev`, `file` and `curl`, and what the app needs to compile.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target}
packages=$target/packages
# The window about the app shows it.
RIPGRIP_BUILD=${GITHUB_SHA:-$(git rev-parse HEAD)}
export RIPGRIP_BUILD
cargo build --locked --release
version=$(cargo pkgid -p ripgrip-app | sed 's/.*[#@]//')
machine=$(uname -m)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$packages"

# The files of the app, in the folders where a Linux desktop looks for them.
app=$work/app
install -D -m 755 "$target/release/ripgrip" "$app/usr/bin/ripgrip"
install -D -m 644 packaging/linux/ripgrip.desktop -t "$app/usr/share/applications"
install -D -m 644 packaging/linux/ripgrip.svg -t "$app/usr/share/icons/hicolor/scalable/apps"
install -D -m 644 packaging/linux/ripgrip.png -t "$app/usr/share/icons/hicolor/256x256/apps"
install -D -m 644 LICENSE THIRD_PARTY.md packaging/licenses.html packaging/DuckDB-LICENSE.txt \
  crates/ripgrip-app/assets/*/*-LICENSE.txt -t "$app/usr/share/doc/ripgrip"

# ------------------------------------------------------------------------------
# .deb
# ------------------------------------------------------------------------------

cp -R "$app" "$work/deb"
mkdir "$work/deb/DEBIAN" "$work/debian"
# `dpkg-shlibdeps` finds the packages of all linked libraries, but wants to run in the source
# folder of a package. It cannot see Vulkan, which the app only opens while it runs.
touch "$work/debian/control"
libraries=$(cd "$work" && dpkg-shlibdeps -O deb/usr/bin/ripgrip | sed 's/^shlibs:Depends=//')
cat >"$work/deb/DEBIAN/control" <<CONTROL
Package: ripgrip
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: chojs23 <chojs23@users.noreply.github.com>
Section: database
Priority: optional
Installed-Size: $(du -sk "$app" | cut -f1)
Depends: $libraries, libvulkan1
Recommends: mesa-vulkan-drivers, openssh-client, xdg-desktop-portal
Suggests: gnome-keyring
Homepage: https://ripgrip.dev
Description: Client for SQL and NoSQL databases
 Shows the structure of databases, runs queries, and edits, compares, copies
 and exports data.
 .
 Works with PostgreSQL, CockroachDB, Amazon Redshift, MySQL, MariaDB, SQLite,
 DuckDB, ClickHouse, SQL Server, Oracle, MongoDB, Redis and DynamoDB.
CONTROL
deb=$packages/ripgrip-linux-$machine.deb
dpkg-deb --root-owner-group --build "$work/deb" "$deb"

# ------------------------------------------------------------------------------
# AppImage
# ------------------------------------------------------------------------------

# These programs come from the internet and run here, so nothing else than exactly the
# checked versions is accepted.
case $machine in
x86_64)
  linuxdeploy=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
  appimagetool=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
  runtime=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
  ;;
aarch64)
  linuxdeploy=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff
  appimagetool=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
  runtime=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
  ;;
*)
  echo "No AppImage tools are known for $machine." >&2
  exit 1
  ;;
esac
fetch() {
  curl --fail --silent --show-error --location --output "$work/$1" "$2"
  echo "$3  $work/$1" | sha256sum --check --quiet
  chmod +x "$work/$1"
}
github=https://github.com
fetch linuxdeploy "$github/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-$machine.AppImage" $linuxdeploy
fetch appimagetool "$github/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$machine.AppImage" $appimagetool
fetch runtime "$github/AppImage/type2-runtime/releases/download/20251108/runtime-$machine" $runtime

# The tools are AppImages too. This lets them run without FUSE, as in a container.
export APPIMAGE_EXTRACT_AND_RUN=1
# Copies the libraries that a system may lack. Those that belong to the system, such as the
# graphics drivers, stay out.
"$work/linuxdeploy" --appdir "$app"
image=$packages/ripgrip-linux-$machine.AppImage
ARCH=$machine "$work/appimagetool" --runtime-file "$work/runtime" "$app" "$image"
echo "$deb"
echo "$image"
