#!/usr/bin/env python3
"""Writes the package ripgrip-bin of the Arch User Repository for a release:

    packaging/aur.py <clone of ssh://aur@aur.archlinux.org/ripgrip-bin.git> <update.json
"""

import json
import pathlib
import sys

NAME = "ripgrip-bin"
DESCRIPTION = "Client for SQL and NoSQL databases"
HOMEPAGE = "https://ripgrip.dev"
DOWNLOADS = "https://github.com/chojs23/ripgrip/releases/download"
DEPENDS = [
    "gcc-libs",
    "glibc",
    "hicolor-icon-theme",
    "krb5",
    "libxcb",
    "libxkbcommon",
    "libxkbcommon-x11",
    "vulkan-icd-loader",
]
OPTIONAL = {
    "org.freedesktop.secrets": "keep passwords",
    "openssh": "connect through an SSH server",
    "xdg-desktop-portal": "open and save files",
}

# The program comes from the .deb. It is compiled on an old Ubuntu, so Arch Linux always is new enough for it.
PKGBUILD = """\
# Maintainer: chojs23 <chojs23 at users dot noreply dot github dot com>

pkgname={name}
pkgver={version}
pkgrel=1
pkgdesc='{description}'
arch=('x86_64')
url='{homepage}'
license=('Apache-2.0')
depends=({depends})
optdepends=({optional})
provides=('ripgrip')
conflicts=('ripgrip')
options=('!strip' '!debug')
source=("ripgrip-$pkgver.deb::{downloads}/v$pkgver/{file}")
sha256sums=('{sha256}')

package() {{
  bsdtar -xf data.tar.zst -C "$pkgdir"
  install -d "$pkgdir/usr/share/licenses"
  mv "$pkgdir/usr/share/doc/ripgrip" "$pkgdir/usr/share/licenses/$pkgname"
  rmdir "$pkgdir/usr/share/doc"
}}
"""

# The license of the two files here, which the AUR asks for. The one of the app is Apache-2.0.
LICENSE = """\
Copyright chojs23

Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
"""


def info(version: str, file: dict[str, str]) -> str:
    """What `makepkg --printsrcinfo` prints, which only runs on Arch Linux."""
    fields = [
        ("pkgdesc", DESCRIPTION),
        ("pkgver", version),
        ("pkgrel", "1"),
        ("url", HOMEPAGE),
        ("arch", "x86_64"),
        ("license", "Apache-2.0"),
        *(("depends", name) for name in DEPENDS),
        *(("optdepends", f"{name}: {use}") for name, use in OPTIONAL.items()),
        ("provides", "ripgrip"),
        ("conflicts", "ripgrip"),
        ("options", "!strip"),
        ("options", "!debug"),
        ("source", f"ripgrip-{version}.deb::{DOWNLOADS}/v{version}/{file['name']}"),
        ("sha256sums", file["sha256"]),
    ]
    return f"pkgbase = {NAME}\n" + "".join(f"\t{key} = {value}\n" for key, value in fields) + f"\npkgname = {NAME}\n"


def main(folder: pathlib.Path) -> None:
    feed = json.loads(json.load(sys.stdin)["feed"])
    version, file = feed["version"], feed["files"]["linux-x86_64-deb"]
    package = PKGBUILD.format(
        name=NAME,
        version=version,
        description=DESCRIPTION,
        homepage=HOMEPAGE,
        downloads=DOWNLOADS,
        depends=" ".join(f"'{name}'" for name in DEPENDS),
        optional="\n            ".join(f"'{name}: {use}'" for name, use in OPTIONAL.items()),
        file=file["name"],
        sha256=file["sha256"],
    )
    for name, text in (("PKGBUILD", package), (".SRCINFO", info(version, file)), ("LICENSE", LICENSE)):
        (folder / name).write_text(text)
        print(folder / name)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(pathlib.Path(sys.argv[1]))
