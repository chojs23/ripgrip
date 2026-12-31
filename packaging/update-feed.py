#!/usr/bin/env python3
"""Makes update.json, which tells the app about a new release.

    packaging/update-feed.py <folder with the packages> <private key>

The folder has all packages of one version. The key is the private one of packaging/update-key.pub.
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

# The .deb is not among them, as only the package manager can replace what it has installed.
PACKAGE = re.compile(r"ripgrip-(\d+\.\d+\.\d+)-(macos|linux|windows)-(\w+?)(?:\.dmg|\.AppImage|-setup\.exe)")
# As Rust calls them.
PROCESSORS = {"arm64": "aarch64", "aarch64": "aarch64", "x64": "x86_64", "x86_64": "x86_64"}


def main(folder: pathlib.Path, key: pathlib.Path) -> None:
    files, versions = {}, set()
    for path in sorted(folder.iterdir()):
        if package := PACKAGE.fullmatch(path.name):
            version, system, processor = package.groups()
            versions.add(version)
            files[f"{system}-{PROCESSORS[processor]}"] = {
                "name": path.name,
                "size": path.stat().st_size,
                "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
            }
    if len(versions) != 1:
        sys.exit(f"There have to be packages of one version in {folder}, but there are those of {len(versions)}.")
    feed = json.dumps({"version": versions.pop(), "files": files})
    # The purpose is a part of what is signed, so no other signature of the key fits here.
    sign = ["ssh-keygen", "-Y", "sign", "-q", "-f", str(key), "-n", "ripgrip-update"]
    signature = subprocess.run(sign, input=feed.encode(), stdout=subprocess.PIPE, check=True).stdout.decode()
    (folder / "update.json").write_text(json.dumps({"feed": feed, "signature": signature}, indent=2) + "\n")
    print(f"{folder / 'update.json'}: {', '.join(files)}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]))
