#!/usr/bin/env python3
"""Makes the website ripgrip.dev: python3 site/build.py [folder]

The home page is at the top, and the manual below /manual/. To look at it, open index.html in the
folder, which is target/site unless another one is named.

The addresses of the downloads and the titles of the pictures come from the pages of the manual, so
both always agree. The other texts are in words.json.
"""
import html
import json
import re
import shutil
import sys
from pathlib import Path

SITE = Path(__file__).resolve().parent
MANUAL = SITE.parent / "manual"
ADDRESS = "https://ripgrip.dev/"
APP = SITE.parent / "crates/ripgrip-app"
DATABASES = {
    "postgresql": "PostgreSQL", "mysql": "MySQL", "mariadb": "MariaDB", "sqlite": "SQLite", "sqlserver": "SQL Server",
    "mongodb": "MongoDB", "redis": "Redis", "dynamodb": "DynamoDB", "cockroachdb": "CockroachDB", "redshift": "Redshift",
}
# A picture, and the part of the manual about it, which gives it its title.
PICTURES = {"edit-pending": "editing", "diagram": "diagrams", "compare-structure": "compare#structure", "status": "status"}

WORDS = json.loads((SITE / "words.json").read_text())
FRAME = (SITE / "home.html").read_text()


def section(folder, target):
    page, _, id = target.partition("#")
    text = (folder / f"{page}.html").read_text()
    start = text.index(f'<section id="{id}">' if id else "<section>")
    return text[start:text.index("</section>", start)]


def title(folder, target):
    return re.search(r"<h[12]>(.+?)</h[12]>", section(folder, target))[1]


def link(target):
    page, _, id = target.partition("#")
    return f"{page}.html" + (f"#{id}" if id else "")


def picture(folder, up, name, alt="", first=False):
    bits = int.from_bytes((folder / f"images/{name}.webp").read_bytes()[21:25], "little")
    width, height = (bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1
    return (
        f'<picture><source srcset="{up}images/{name}-dark.webp" media="(prefers-color-scheme: dark)">'
        f'<img src="{up}images/{name}.webp" width="{width // 2}" height="{height // 2}" alt="{html.escape(alt)}"{"" if first else " loading=lazy"}></picture>'
    )


def home(language):
    words = WORDS[language]
    is_english = language == "en"
    folder = MANUAL if is_english else MANUAL / language
    up = "" if is_english else "../"
    manual = f"{up}manual/" if is_english else f"{up}manual/{language}/"

    downloads = []
    for system, files in re.findall(r"<tr><td>(\w+)</td><td>(<a .+?)</td>", section(folder, "start#install")):
        files = "".join(f"<li>{file}</li>" for file in re.findall(r"<a .+?</a>", files))
        downloads.append(f'<div data-system="{system.lower()}" data-label="{words["download-for"].format(system)}"><h3>{system}</h3><ul>{files}</ul></div>')
    features = [
        f"<div><h3>{title}</h3><ul>" + "".join(f'<li><a href="{manual}{link(target)}">{text}</a></li>' for target, text in items.items()) + "</ul></div>"
        for title, items in words["groups"]
    ]
    # An address with a name that no section has would lead to the top of the page without a word.
    for target in [*PICTURES.values(), *(target for _, items in words["groups"] for target in items)]:
        section(folder, target)
    values = {
        **words, "lang": language, "up": up, "manual-folder": manual,
        "address": ADDRESS if is_english else f"{ADDRESS}{language}/",
        "downloads": "\n".join(downloads),
        "overview": picture(folder, manual, "overview", first=True),
        "logos": "\n".join(
            f'<li><picture><source srcset="{up}logos/{file}-dark.svg" media="(prefers-color-scheme: dark)">'
            f'<img src="{up}logos/{file}.svg" width="36" height="36" alt=""></picture>{name}</li>' for file, name in DATABASES.items()),
        "features-list": "\n".join(features),
        "pictures": "\n".join(
            f'<li><a href="{manual}{link(target)}">{picture(folder, manual, name)}{title(folder, target)}</a></li>' for name, target in PICTURES.items()),
        "alternates": "\n".join(
            f'<link rel="alternate" hreflang="{other}" href="{ADDRESS}{"" if other == "en" else other + "/"}">' for other in WORDS),
        "languages": "\n".join(
            f'<li><a href="{up}{"" if other == "en" else other + "/"}index.html" lang="{other}" hreflang="{other}"'
            f'{" aria-current=true" if other == language else ""}>{names["name"]}</a></li>'
            for other, names in WORDS.items()),
    }
    return re.sub(r"\{\{([a-z-]+)\}\}", lambda found: values[found[1]], FRAME)


def main(target):
    # Only an earlier website gives way, and no other folder that is named by mistake.
    if (target / "sitemap.xml").exists():
        shutil.rmtree(target)
    # What the pages of the manual are made of is not a part of the website.
    shutil.copytree(MANUAL, target / "manual", ignore=lambda folder, names: [name for name in names if name == "source" or name[0] == "."])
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
    for language in WORDS:
        folder = target if language == "en" else target / language
        folder.mkdir(exist_ok=True)
        (folder / "index.html").write_text(home(language))
    pages = [str(path.relative_to(target)).removesuffix("index.html") for path in sorted(target.rglob("*.html"))]
    rows = "\n".join(f"<url><loc>{ADDRESS}{page}</loc></url>" for page in pages)
    (target / "sitemap.xml").write_text(
        f'<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n{rows}\n</urlset>\n')
    (target / "robots.txt").write_text(f"Sitemap: {ADDRESS}sitemap.xml\n")
    print(f"{target}: {len(pages)} pages")


if __name__ == "__main__":
    main(Path(sys.argv[1]) if sys.argv[1:] else SITE.parent / "target/site")
