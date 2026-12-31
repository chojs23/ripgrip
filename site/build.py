#!/usr/bin/env python3
"""Makes the website ripgrip.dev: python3 site/build.py [folder]

The home page is at the top, and the manual below /manual/. To look at it, open index.html in the
folder, which is target/site unless another one is named.

The home page takes its downloads and what it says about a feature from the pages of the manual, so
both always agree, in every language.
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
DATABASES = ["PostgreSQL", "MySQL", "MariaDB", "SQLite", "SQL Server", "MongoDB", "Redis", "DynamoDB", "CockroachDB", "Amazon Redshift"]
# A picture, the part of the manual about it, and the sentence there that says what it is for.
FEATURES = [
    ("completion", "editor", ("editor#completion", 0)),
    ("edit-pending", "editing", ("editing", 0)),
    ("modify-table", "schemas#modify", ("schemas#modify", 0)),
    ("status", "status", ("status#overview", 0)),
    ("diagram", "diagrams", ("diagrams", 0)),
    ("compare-structure", "compare", ("compare#structure", 0)),
    ("redis", "redis", ("redis#browse", 1)),
    ("chart", "charts#chart", ("charts#chart", 0)),
]
# What has no picture here.
MORE = ["plans", "safe-changes", "import-export", "test-data", "permissions", "check", "mongodb", "dynamodb", "mcp"]

WORDS = json.loads((SITE / "words.json").read_text())
FRAME = (SITE / "home.html").read_text()


def section(folder, target):
    page, _, id = target.partition("#")
    text = (folder / f"{page}.html").read_text()
    start = text.index(f'<section id="{id}">' if id else "<section>")
    return text[start:text.index("</section>", start)]


def title(folder, target):
    return re.search(r"<h[12]>(.+?)</h[12]>", section(folder, target))[1]


def sentence(folder, target, number):
    text = " ".join(re.findall(r"<p>(.+?)</p>", section(folder, target).split("</aside>")[-1], re.DOTALL))
    # The links in it would lead to the wrong folder from here.
    return re.split(r"(?<=\.)\s+|(?<=。)", re.sub(r"</?a\b[^>]*>", "", text))[number]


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
    comma = "、" if language in ("ja", "zh") else ", "

    install, downloads = section(folder, "start#install"), []
    for system, links in re.findall(r"<tr><td>(\w+)</td><td>(<a .+?)</td>", install):
        links = re.findall(r'<a href="([^"]+)">(.+?)</a>', links)
        buttons = " ".join(f'<a href="{address}">{name}</a>' for address, name in links)
        downloads.append(f'<div data-system="{system.lower()}"><h3>{system}</h3><p>{buttons}</p></div>')
    features = [
        f'<section class="{name}"><h2><a href="{manual}{target.replace("#", ".html#") if "#" in target else target + ".html"}">'
        f"{title(folder, target)}</a></h2><p>{sentence(folder, *text)}</p>{picture(folder, manual, name)}</section>"
        for name, target, text in FEATURES
    ]
    values = {
        **words, "lang": language, "up": up, "manual-folder": manual,
        "address": ADDRESS if is_english else f"{ADDRESS}{language}/",
        "databases": comma.join(DATABASES),
        "download": re.findall(r"<th>(.*?)</th>", install)[1],
        "downloads": "\n".join(downloads),
        "overview": picture(folder, manual, "overview", first=True),
        "features": "\n".join(features),
        "others": "\n".join(f'<li><a href="{manual}{page}.html">{title(folder, page)}</a></li>' for page in MORE),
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
