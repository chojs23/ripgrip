#!/usr/bin/env python3
"""Writes how winget installs a release, for a pull request to github.com/microsoft/winget-pkgs:

    packaging/winget.py <clone of winget-pkgs> <update.json
"""

import json
import pathlib
import sys

ID = "chojs23.ripgrip"
SCHEMA = "1.28.0"
RELEASES = "https://github.com/chojs23/ripgrip/releases"

VERSION = """\
DefaultLocale: en-US
"""

# The product code is the AppId of windows/installer.iss, to which Inno Setup adds "_is1". With it winget also knows an
# app that somebody has installed without winget, and one that has updated itself.
INSTALLER = """\
InstallerType: inno
MinimumOSVersion: 10.0.0.0
InstallModes:
- interactive
- silent
- silentWithProgress
UpgradeBehavior: install
FileExtensions:
- db
- duckdb
- parquet
- sql
- sqlite
- sqlite3
ProductCode: '{{80CAEB25-719F-4CA0-90EC-1AE67496696A}}_is1'
Installers:
- Architecture: x64
  Scope: user
  InstallerUrl: {url}
  InstallerSha256: {sha256}
  InstallerSwitches:
    Custom: /CURRENTUSER
- Architecture: x64
  Scope: machine
  InstallerUrl: {url}
  InstallerSha256: {sha256}
  InstallerSwitches:
    Custom: /ALLUSERS
  ElevationRequirement: elevatesSelf
"""

LOCALE = """\
PackageLocale: en-US
Publisher: chojs23
PublisherUrl: https://github.com/chojs23
PublisherSupportUrl: https://github.com/chojs23/ripgrip/issues
PackageName: ripgrip
PackageUrl: https://ripgrip.dev/
License: Apache-2.0
LicenseUrl: https://github.com/chojs23/ripgrip/blob/v{version}/LICENSE
ShortDescription: Client for SQL and NoSQL databases
Description: |-
  Shows the structure of databases, runs queries, and edits, compares, copies and exports data.
  Works with PostgreSQL, CockroachDB, Amazon Redshift, MySQL, MariaDB, SQLite, DuckDB, ClickHouse, SQL Server, Oracle,
  MongoDB, Redis and DynamoDB.
Moniker: ripgrip
Tags:
- database
- database-client
- mongodb
- mysql
- postgresql
- redis
- sql
- sqlite
ReleaseNotesUrl: {releases}/tag/v{version}
Documentations:
- DocumentLabel: Manual
  DocumentUrl: https://ripgrip.dev/manual/
"""


def main(repository: pathlib.Path) -> None:
    feed = json.loads(json.load(sys.stdin)["feed"])
    version, setup = feed["version"], feed["files"]["windows-x86_64"]
    folder = repository / "manifests" / ID[0] / ID.replace(".", "/") / version
    folder.mkdir(parents=True, exist_ok=True)
    known = {
        "version": version,
        "releases": RELEASES,
        "url": f"{RELEASES}/download/v{version}/{setup['name']}",
        "sha256": setup["sha256"].upper(),
    }
    for kind, name, text in (
        ("version", ID, VERSION),
        ("installer", f"{ID}.installer", INSTALLER),
        ("defaultLocale", f"{ID}.locale.en-US", LOCALE),
    ):
        file = folder / f"{name}.yaml"
        # winget-pkgs wants the line breaks of Windows.
        file.write_text(
            f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.{kind}.{SCHEMA}.schema.json\n\n"
            f"PackageIdentifier: {ID}\nPackageVersion: {version}\n"
            + text.format(**known)
            + f"ManifestType: {kind}\nManifestVersion: {SCHEMA}\n",
            newline="\r\n",
        )
        print(file)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(pathlib.Path(sys.argv[1]))
