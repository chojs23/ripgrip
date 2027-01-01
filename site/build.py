#!/usr/bin/env python3
"""Makes the website ripgrip.dev: python3 site/build.py [folder]

The home page is at the top, and the manual below /manual/. To look at it, open index.html in the
folder, which is target/site unless another one is named.

The home page is in English only, the manual in all its languages. The addresses of the downloads and
the titles of the pictures come from the manual, so both always agree.
"""
import re
import shutil
import subprocess
import sys
from pathlib import Path

SITE = Path(__file__).resolve().parent
MANUAL = SITE.parent / "target/manual"
APP = SITE.parent / "crates/ripgrip-app"
ADDRESS = "https://ripgrip.dev/"
DATABASES = {
    "postgresql": "PostgreSQL", "mysql": "MySQL", "mariadb": "MariaDB", "sqlite": "SQLite", "duckdb": "DuckDB",
    "clickhouse": "ClickHouse", "sqlserver": "SQL Server", "oracle": "Oracle", "mongodb": "MongoDB", "redis": "Redis",
    "dynamodb": "DynamoDB", "cockroachdb": "CockroachDB", "redshift": "Redshift",
}
# A picture, and the page of the manual about it, which gives it its title.
PICTURES = {"edit-pending": "editing.html", "diagram": "diagrams.html", "compare-structure": "compare.html#structure", "status": "status.html"}


def section(link):
    page, _, id = link.partition("#")
    text = (MANUAL / page).read_text()
    start = text.index(f'<section id="{id}">' if id else "<section>")
    return text[start:text.index("</section>", start)]


def title(link):
    return re.search(r"<h[12]>(.+?)</h[12]>", section(link))[1]


def picture(name, loading=" loading=lazy"):
    bits = int.from_bytes((MANUAL / f"images/{name}.webp").read_bytes()[21:25], "little")
    width, height = (bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1
    return (
        f'<picture><source srcset="manual/images/{name}-dark.webp" media="(prefers-color-scheme: dark)">'
        f'<img src="manual/images/{name}.webp" width="{width // 2}" height="{height // 2}" alt=""{loading}></picture>'
    )


def home():
    downloads = []
    for system, files in re.findall(r"<tr><td>(\w+)</td><td>(<a .+?)</td>", section("start.html#install")):
        files = "".join(f"<li>{file}</li>" for file in re.findall(r"<a .+?</a>", files))
        downloads.append(f'<div data-system="{system}"><h3>{system}</h3><ul>{files}</ul></div>')
    *most, last = DATABASES.values()
    parts = {
        "databases": f"{', '.join(most)} and {last}",
        "overview": picture("overview", loading=""),
        "logos": "\n".join(
            f'<li><picture><source srcset="logos/{file}-dark.svg" media="(prefers-color-scheme: dark)">'
            f'<img src="logos/{file}.svg" width="36" height="36" alt=""></picture>{name}</li>' for file, name in DATABASES.items()),
        "pictures": "\n".join(f'<li><a href="manual/{link}">{picture(name)}{title(link)}</a></li>' for name, link in PICTURES.items()),
        "downloads": "\n".join(downloads),
    }
    return re.sub(r"\{\{(\w+)\}\}", lambda found: parts[found[1]], (SITE / "home.html").read_text())


def main(target):
    # Stops here if a page of the manual does not fit the app.
    subprocess.run([sys.executable, SITE.parent / "docs/build.py"], check=True)
    # Only an earlier website gives way, and no other folder that is named by mistake.
    if (target / "sitemap.xml").exists():
        shutil.rmtree(target)
    shutil.copytree(MANUAL, target / "manual")
    for name in ("home.css", "home.js"):
        shutil.copy(SITE / name, target)
    # The app paints each logo in one colour, and in another one on a dark window. These are the same.
    (target / "logos").mkdir()
    shutil.copy(APP / "assets/logos/Devicon-LICENSE.txt", target / "logos")
    colours = re.findall(r'logos/(\w+)\.svg"\), 0x(\w{6}), 0x(\w{6})', (APP / "src/logos.rs").read_text())
    for name, light, dark in colours:
        shape = re.sub(r' fill="#?\w+"', "", (APP / f"assets/logos/{name}.svg").read_text())
        for ending, colour in (("", light), ("-dark", dark)):
            (target / f"logos/{name}{ending}.svg").write_text(shape.replace("<svg ", f'<svg fill="#{colour}" ', 1))
    (target / "index.html").write_text(home())
    pages = [str(path.relative_to(target)).removesuffix("index.html") for path in sorted(target.rglob("*.html"))]
    rows = "\n".join(f"<url><loc>{ADDRESS}{page}</loc></url>" for page in pages)
    (target / "sitemap.xml").write_text(
        f'<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n{rows}\n</urlset>\n')
    (target / "robots.txt").write_text(f"Sitemap: {ADDRESS}sitemap.xml\n")
    print(f"{target}: {len(pages)} pages")


if __name__ == "__main__":
    main(Path(sys.argv[1]) if sys.argv[1:] else SITE.parent / "target/site")
