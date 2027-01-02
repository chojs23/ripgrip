#!/usr/bin/env python3
"""Makes update.json, which tells the app about a new release.

    packaging/update-feed.py <version> <folder with its packages> <private key>

The key is the private one of packaging/update-key.pub.
`ssh-keygen` asks for its passphrase. Put update.json next to the packages in the release.

Make the key once, and keep it where nobody else gets it. Without it, no installed app accepts
another update:

    ssh-keygen -t ed25519 -C "ripgrip updates" -f <private key>
"""

import hashlib
import json
import pathlib
import re
import subprocess
import sys

# The names have no version, so that the links on the website always lead to the newest release. No app installs the
# .deb by itself, as only the package manager can replace what it has installed. aur.py takes its checksum from here.
PACKAGE = re.compile(r"ripgrip-(macos|linux|windows)-(\w+?)(?:\.dmg|\.AppImage|-setup\.exe|\.(zip|deb))")
# As Rust calls them.
PROCESSORS = {"arm64": "aarch64", "aarch64": "aarch64", "x64": "x86_64", "x86_64": "x86_64"}


def main(version: str, folder: pathlib.Path, key: pathlib.Path) -> None:
    files = {}
    for path in sorted(folder.iterdir()):
        if package := PACKAGE.fullmatch(path.name):
            system, processor, archive = package.groups()
            # Windows and Linux have two packages, and each only replaces its own kind.
            files["-".join(filter(None, [system, PROCESSORS[processor], archive]))] = {
                "name": path.name,
                "size": path.stat().st_size,
                "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
            }
    if not files:
        sys.exit(f"There are no packages in {folder}.")
    feed = json.dumps({"version": version, "files": files})
    # The purpose is a part of what is signed, so no other signature of the key fits here.
    sign = ["ssh-keygen", "-Y", "sign", "-q", "-f", str(key), "-n", "ripgrip-update"]
    signature = subprocess.run(sign, input=feed.encode(), stdout=subprocess.PIPE, check=True).stdout.decode()
    (folder / "update.json").write_text(json.dumps({"feed": feed, "signature": signature}, indent=2) + "\n")
    print(f"{folder / 'update.json'}: {', '.join(files)}")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]))
