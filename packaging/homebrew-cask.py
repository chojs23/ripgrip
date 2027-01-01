#!/usr/bin/env python3
"""Writes how Homebrew installs the newest release. To renew it in the tap after a release:

    curl -fsSL https://github.com/chojs23/ripgrip/releases/latest/download/update.json |
        packaging/homebrew-cask.py >homebrew-tap/Casks/ripgrip.rb
"""

import json
import sys

# The app is not notarized, so macOS would refuse to open it while it has the mark of a download. Homebrew has compared
# the file with the checksum by then.
# `auto_updates` leaves the updates to the app, which only takes signed ones.
CASK = """\
cask "ripgrip" do
  arch arm: "arm64", intel: "x86_64"

  version "{version}"
  sha256 arm:   "{arm}",
         intel: "{intel}"

  url "https://github.com/chojs23/ripgrip/releases/download/v#{{version}}/ripgrip-macos-#{{arch}}.dmg"
  name "ripgrip"
  desc "SQL and NoSQL database client"
  homepage "https://ripgrip.dev/"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on :macos

  app "ripgrip.app"

  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{{{appdir}}}}/ripgrip.app"]
  end

  zap trash: [
    "~/Library/Application Support/ripgrip",
    "~/Library/Preferences/io.github.chojs23.ripgrip.plist",
  ]

  caveats <<~EOS
    ripgrip is not notarized by Apple. This cask removes the quarantine
    attribute, so macOS opens it without a warning.
  EOS
end
"""


def main() -> None:
    feed = json.loads(json.load(sys.stdin)["feed"])
    hashes = {system: feed["files"][f"macos-{system}"]["sha256"] for system in ("aarch64", "x86_64")}
    sys.stdout.write(CASK.format(version=feed["version"], arm=hashes["aarch64"], intel=hashes["x86_64"]))


if __name__ == "__main__":
    main()
