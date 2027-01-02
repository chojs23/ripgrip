#!/bin/bash
# Fails if the app would not accept this list of packages as an update, because another key has signed it or nobody has:
#
#   packaging/check-feed.sh update.json
set -euo pipefail

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
python3 - "$1" "$work" <<'PYTHON'
import json, pathlib, sys
signed = json.loads(pathlib.Path(sys.argv[1]).read_text())
work = pathlib.Path(sys.argv[2])
(work / "feed").write_text(signed["feed"])
(work / "feed.sig").write_text(signed["signature"])
PYTHON
echo "ripgrip $(cat "$(dirname "$0")/update-key.pub")" >"$work/signers"
ssh-keygen -Y verify -f "$work/signers" -I ripgrip -n ripgrip-update -s "$work/feed.sig" <"$work/feed"
