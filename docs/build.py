"""Makes the pages of the manual: python3 docs/build.py [language]

They are in target/manual afterwards. To look at them, open index.html there.

Every name of a button, menu or shortcut in the texts is compared with the app itself. So a
page that no longer fits the app stops the build instead of misleading its reader.

Each language has a folder with its pages. All have the same sections with the same pictures as
`en`, and the build says where one of them lacks something.
"""
import html
import json
import re
import shutil
import sys
from pathlib import Path

SOURCE = Path(__file__).resolve().parent
TARGET = SOURCE.parent / "target/manual"
APP = SOURCE.parent / "crates/ripgrip-app"
problems = []

FRAME = (SOURCE / "page.html").read_text()
# English is the one that the others have to follow. The menu shows them in the order of the app.
LANGUAGES = ["en", "de", "es", "fr", "ko", "ja", "zh"]
# The words around the texts, and the titles of the groups in the list of contents.
WORDS = {language: json.loads((SOURCE / language / "words.json").read_text()) for language in LANGUAGES}


# ----------------------------------------------------------------------------
# What the app calls its buttons, menus and keys
# ----------------------------------------------------------------------------

# The names of databases, abbreviations and signs are the same in every language, so nobody translates them.
SAME = {"+", "?", "SQL", "TLS", "URL"}
APP_WORDS = {
    language: json.loads((APP / f"assets/languages/{language}.json").read_text()) for language in LANGUAGES if language != "en"
}
LABELS = {
    "en": [*APP_WORDS["ko"]["texts"], *APP_WORDS["ko"]["messages"], *re.findall(r'=> "([A-Z][^"]+)"', (APP.parent / "ripgrip-db/src/checkup.rs").read_text())],
    **{language: [*words["texts"].values(), *words["messages"].values()] for language, words in APP_WORDS.items()},
}
LABELS = {language: SAME | {text.removesuffix("…") for text in texts} for language, texts in LABELS.items()}
RUST = {name: (APP / f"src/{name}/mod.rs").read_text() for name in ("editor", "grid", "explorer")}
RUST["app"] = (APP / "src/app/commands.rs").read_text()


def read_menus():
    """The entries below each menu at the top of the window. Submenus count as entries, too."""
    code = RUST["app"].split("pub fn menus()")[1]
    menus, now = {}, "File"
    for is_sub, menu, entry in re.findall(
        r'(submenu\()?Menu::new\((?:tr!\(")?(.*?)"?\)|MenuItem::(?:os_)?action\(tr!\("(.*?)"\)',
        # The help menu is put together in a variable, and the first one has the name of the app.
        code.replace("let mut help = vec![", 'Menu::new(tr!("Help"))').replace("Menu::new(NAME)", "Menu::new(ripgrip)"),
    ):
        if menu and not is_sub:
            now = menu
        else:
            menus.setdefault(now, set()).add(menu or entry)
    return menus


def translated(text, language):
    return text if language == "en" else APP_WORDS[language]["texts"].get(text, text)


def read_keys(code):
    """The usual key of each command, as (macOS, Windows and Linux). A key that depends on the
    system is a variable in the code, so its two values are looked up first."""
    text = r'(?:Some\()?(?:"([^"]*)"|None)\)?'
    variables = {}
    for names, system, yes, no, true, false in re.findall(
        r'let (\(?[a-z_, ]+\)?)\s*=\s*(?:if cfg!\(target_os = "(\w+)"\)\s*\{\s*(.+?)\s*\}\s*else\s*\{\s*(.+?)\s*\}'
        r'|match cfg!\(target_os = "macos"\)\s*\{\s*true => (.+?\)),\s*false => (.+?\)),\s*\});',
        code, re.DOTALL,
    ):
        mac, other = (true, false) if true else (yes, no) if system == "macos" else (no, no)
        names = re.findall(r"[a-z_]+", names)
        values = zip(re.findall(text, mac), re.findall(text, other))
        variables.update(zip(names, values))
    found = {}
    for id, label, value, name in re.findall(
        r'(?:Command::new\(\s*area,|command\()\s*"([^"]+)",\s*"([^"]+)",\s*(?:"([^"]*)"|(\w+)),', code
    ):
        found[id] = (label, *variables.get(name, (value, value)))
    return found


MENUS = {
    language: {
        translated(menu, language): {translated(entry, language).removesuffix("…") for entry in entries}
        for menu, entries in read_menus().items()
    }
    for language in LANGUAGES
}
KEYS = {area: read_keys(code) for area, code in RUST.items()}
# On macOS the menus are at the top of the screen and need no key.
KEYS["app"]["menu"] = (KEYS["app"]["menu"][0], None, KEYS["app"]["menu"][2])
COMMANDS = {id: command for area in KEYS.values() for id, command in area.items()}

MAC = {"secondary": "⌘", "cmd": "⌘", "ctrl": "⌃", "alt": "⌥", "shift": "⇧"}
OTHER = {"secondary": "Ctrl", "ctrl": "Ctrl", "alt": "Alt", "shift": "Shift", "cmd": "Win"}
NAMES = {
    "enter": ("↩", "Enter"), "backspace": ("⌫", "Backspace"), "delete": ("⌦", "Delete"), "escape": ("Esc", "Esc"),
    "up": ("↑", "Up"), "down": ("↓", "Down"), "left": ("←", "Left"), "right": ("→", "Right"), "space": ("Space", "Space"),
    "pageup": ("Page Up", "Page Up"), "pagedown": ("Page Down", "Page Down"), "tab": ("Tab", "Tab"), "insert": ("Insert", "Insert"),
}
# macOS sends the sign that a key types together with Shift, not the key itself.
TYPED = {"}": "]", "{": "[", "*": "8", ">": ".", "<": ","}


def key(value, is_mac):
    parts = re.fullmatch(r"((?:[a-z]+-)*)(.+)", value)
    held, last = parts[1].split("-")[:-1], parts[2]
    if last in TYPED:
        held, last = [*held, "shift"], TYPED[last]
    if last in MAC:
        return (MAC if is_mac else OTHER)[last]
    last = NAMES[last][0 if is_mac else 1] if last in NAMES else last.upper()
    if is_mac:
        signs = "".join(sign for sign in "⌃⌥⇧⌘" if sign in {MAC[one] for one in held})
        return signs + (" " if signs and last[1:].isalpha() else "") + last
    order = ["Ctrl", "Win", "Alt", "Shift"]
    return "+".join([*sorted({OTHER[one] for one in held}, key=order.index), last])


def keys(mac, other):
    if mac and mac == other and key(mac, True) == key(other, False):
        return f"<kbd>{key(mac, True)}</kbd>"
    mac = f'<kbd class="mac">{html.escape(key(mac, True))}</kbd>' if mac else ""
    other = f'<kbd class="pc">{html.escape(key(other, False))}</kbd>' if other else ""
    return mac + other


# ----------------------------------------------------------------------------
# From a page source to HTML
# ----------------------------------------------------------------------------

SQL_WORDS = (
    "SELECT FROM WHERE JOIN LEFT ON AND OR NOT IN AS GROUP BY ORDER HAVING LIMIT INSERT INTO VALUES UPDATE SET DELETE CREATE "
    "TABLE INDEX DROP ALTER ADD COLUMN NULL IS BETWEEN CASE WHEN THEN ELSE END DESC ASC WITH USE SHOW EXPLAIN BEGIN COMMIT "
    "ROLLBACK DISTINCT UNION ALL PRIMARY KEY REFERENCES DEFAULT TRUNCATE CONCURRENTLY"
).split()
SQL = re.compile(
    r"(?P<comment>--.*)|(?P<string>'[^']*'|\"[^\"]*\")|(?P<number>\b\d+(?:\.\d+)?\b)"
    rf"|(?P<keyword>\b(?:{'|'.join(SQL_WORDS)})\b)|(?P<function>\b[a-z_]+(?=\())"
)


def code(lines, is_sql):
    """A sample. `>` at the start of a line puts it into the green frame that the editor draws around
    the statement that would run, and `|>` stands for the caret."""
    def paint(line):
        line = line if not is_sql else SQL.sub(lambda m: f"\x01{m.lastgroup[0]}{m[0]}\x02", line)
        line = html.escape(line, quote=False).replace("|&gt;", '<i class="caret"></i>')
        return re.sub(r"\x01(.)(.*?)\x02", r'<span class="\1">\2</span>', line, flags=re.DOTALL)

    out, frame = [], []
    for line in [*lines, None]:
        if line is not None and line.startswith(">"):
            frame.append(paint(line[2:]))
            continue
        if frame:
            out.append('<span class="frame">' + "\n".join(frame) + "</span>")
            frame = []
        if line is not None:
            out.append(paint(line))
    return f"<pre><code>{chr(10).join(out)}</code></pre>"


class Page:
    def __init__(self, manual, name):
        self.manual = manual
        self.name = name
        lines = (SOURCE / f"{manual.language}/{name}.md").read_text().rstrip().split("\n")
        self.title = lines[0].removeprefix("# ")
        self.sections = [{"title": self.title, "id": "", "lines": []}]
        # A line that sums up the page below its title says nothing that the page doesn't say itself.
        if lines[1]:
            self.problem(f"“{lines[1]}” is directly below the title")
        fenced = False
        for line in lines[2:]:
            fenced ^= line.startswith("```")
            if line.startswith("## ") and not fenced:
                title, _, id = line[3:].partition(" #")
                id = id or re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")
                self.sections.append({"title": title, "id": id, "lines": []})
            else:
                self.sections[-1]["lines"].append(line)

    def problem(self, text):
        problems.append(f"{self.manual.language}/{self.name}: {text}")

    def follow(self, english):
        """Takes over the ids of the English page, so a link leads to the same place in both."""
        if len(self.sections) != len(english.sections):
            return self.problem(f"{len(self.sections)} sections, but {len(english.sections)} in English")
        for mine, other in zip(self.sections, english.sections):
            mine.update(id=other["id"], also=other["title"])
            for what, pattern in (
                ("pictures", r"^!\[.+\]\((.+)\)$"), ("keys", r"^key: (.+)"), ("samples", r"^(```)"), ("table rows", r"^(\|)"),
                ("links", r"(?<!!)\[[^\]]+\]\(([^)]+)\)"), ("shortcuts", r"(\{[=\w][^}]*\})"), ("places", r"^(menu|where|for):"),
            ):
                found, wanted = (re.findall(pattern, "\n".join(one["lines"]), re.MULTILINE) for one in (mine, other))
                # A sentence can name the same key or page twice in one language only.
                if what in ("links", "shortcuts"):
                    found, wanted = set(found), set(wanted)
                if found != wanted:
                    self.problem(f"other {what} in “{mine['title']}” than in English: {found} instead of {wanted}")

    def label(self, text):
        # The French texts of the app have the plain apostrophe, which is easier to search for.
        if text.removesuffix("…").replace("’", "'") not in LABELS[self.manual.language]:
            self.problem(f"the app has no “{text}”")
        return html.escape(text)

    def command(self, id):
        if id.startswith("="):
            mac, _, other = id[1:].partition("|")
            return keys(mac, other or mac)
        if id not in COMMANDS or not any(COMMANDS[id][1:]):
            self.problem(f"no shortcut {id}")
            return ""
        return keys(*COMMANDS[id][1:])

    def link(self, text, target):
        if target.startswith("https:"):
            return f'<a href="{target}">{text}</a>'
        page, _, id = target.partition("#")
        self.manual.links.append((self, page or self.name, id))
        return f'<a href="{page + ".html" if page else ""}{"#" + id if id else ""}">{text}</a>'

    def inline(self, text):
        kept = []

        def keep(made):
            kept.append(made)
            return f"\0{len(kept) - 1}\0"

        text = re.sub(r"`([^`]+)`", lambda m: keep(f"<code>{html.escape(m[1], quote=False)}</code>"), text)
        text = re.sub(r"\{([=\w][^}]*)\}", lambda m: keep(self.command(m[1])), text)
        text = html.escape(text, quote=False)
        text = re.sub(r"\*\*(.+?)\*\*", lambda m: f"<b>{self.label(html.unescape(m[1]))}</b>", text)
        # At the end of a sentence, the dots of a menu item would run into the full stop.
        text = text.replace("…</b>.", "</b>.")
        text = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", lambda m: self.link(m[1], m[2]), text)
        while "\0" in text:
            text = re.sub(r"\0(\d+)\0", lambda m: kept[int(m[1])], text)
        return text

    def side(self, kind, text):
        """A line beside the heading: where the feature is, and its shortcut."""
        if kind == "key":
            return f"<p>{' '.join(self.command(id) for id in text.split())}</p>"
        if text.startswith("ripgrip > "):
            # Only macOS has a menu with the name of the app. The other systems have its entries in these two.
            file, help = (translated(menu, self.manual.language) for menu in ("File", "Help"))
            entry = text.split(" > ")[1].replace("’", "'")
            menu = help if entry in MENUS[self.manual.language].get(help, ()) else file
            other = self.side("menu", text.replace("ripgrip", menu, 1)).replace("<p>", '<p class="pc">')
            return self.path(kind, text).replace("<p>", '<p class="mac">') + other
        return self.path(kind, text)

    def path(self, kind, text):
        first, *rest = text.split(" > ")
        if kind == "menu":
            for one in rest:
                if one.removesuffix("…").replace("’", "'") not in MENUS[self.manual.language].get(first, ()):
                    self.problem(f"no “{one}” in the menu {first}")
        else:
            rest = [self.label(one) for one in rest]
        return f"<p>{' <i>›</i> '.join([first, *rest])}</p>"

    def picture(self, alt, name):
        file = self.manual.images / f"{name}.webp"
        self.manual.used.add(name)
        if not file.exists():
            self.problem(f"no picture {name}")
            return ""
        # The pictures have two pixels for each point, so they are sharp on every screen.
        bits = int.from_bytes(file.read_bytes()[21:25], "little")
        width, height = (bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1
        return (
            f'<picture><source srcset="images/{name}-dark.webp" media="(prefers-color-scheme: dark)">'
            f'<img src="images/{name}.webp" width="{width // 2}" height="{height // 2}" alt="{html.escape(alt)}" loading="lazy"></picture>'
        )

    def table(self, rows):
        head, _, *body = [[self.inline(cell.strip()) for cell in row.strip("|").split("|")] for row in rows]
        line = lambda cells, tag: "<tr>" + "".join(f"<{tag}>{cell}</{tag}>" for cell in cells) + "</tr>"
        return (
            f'<div class="table"><table><thead>{line(head, "th")}</thead><tbody>'
            + "".join(line(row, "td") for row in body) + "</tbody></table></div>"
        )

    def shortcuts(self):
        """All commands of one part of the app that have a key, from the tables of the app."""
        def rows(area):
            made = [f"<tr><td>{html.escape(translated(label, self.manual.language))}</td><td>{keys(mac, other)}</td></tr>"
                    for label, mac, other in KEYS[area].values() if mac or other]
            return f'<div class="table"><table class="keys"><tbody>{"".join(made)}</tbody></table></div>'
        return {area: rows(area) for area in KEYS}

    def blocks(self, lines):
        side, out, at = [], [], 0
        while at < len(lines):
            line = lines[at]
            start = at
            at += 1
            if not line:
                continue
            if line.startswith("for: "):
                out.append(f'<p class="for">{html.escape(line[5:])}</p>')
            elif found := re.match(r"(menu|key|where): (.+)", line):
                side.append(self.side(*found.groups()))
            elif found := re.fullmatch(r"!\[(.+)\]\((.+)\)", line):
                if not out and self.sections[0]["lines"] is not lines:
                    self.problem(f"the picture {found[2]} comes before the text")
                out.append(self.picture(*found.groups()))
            elif line.startswith("```"):
                while lines[at] != "```":
                    at += 1
                out.append(code(lines[start + 1:at], line == "```sql"))
                at += 1
            elif found := re.fullmatch(r"\{\{shortcuts (\w+)\}\}", line):
                out.append(self.shortcuts()[found[1]])
            elif line == "{{contents}}":
                out.append(self.manual.contents_list())
            else:
                while at < len(lines) and lines[at] and not lines[at].startswith(("![", "```", "{{")):
                    at += 1
                part = lines[start:at]
                if line.startswith("|"):
                    out.append(self.table(part))
                elif line.startswith(("- ", "1. ")):
                    tag = "ul" if line.startswith("- ") else "ol"
                    items = re.split(r"\n(?:- |\d+\. )", "\n" + "\n".join(part))[1:]
                    out.append(f"<{tag}>" + "".join(f"<li>{self.inline(joined(item.split()))}</li>" for item in items) + f"</{tag}>")
                elif line.startswith(": "):
                    out.append(f'<p class="note">{self.inline(joined(part)[2:])}</p>')
                elif at - start > 1 and part[1].startswith(": "):
                    term, _, id = line.partition(" #")
                    id = id or re.sub(r"[^a-z0-9]+", "-", term.lower()).strip("-")
                    text = joined(part[1:])[2:]
                    self.manual.enter(self, term, id, self.inline(text), self.title, id.replace("-", " "))
                    out.append(f'<dl><dt id="{id}">{self.inline(term)}</dt><dd>{self.inline(text)}</dd></dl>')
                else:
                    out.append(f"<p>{self.inline(joined(part))}</p>")
        return "".join(side), "\n".join(out)

    def render(self):
        out = []
        for number, section in enumerate(self.sections):
            side, body = self.blocks(section["lines"])
            body = re.sub(r"</dl>\s*<dl>", "", body)
            id = section["id"]
            self.manual.enter(self, section["title"], id, body, self.title if number else "", section.get("also", ""))
            head = f"<h2>{self.inline(section['title'])}</h2>" if number else f"<h1>{self.inline(self.title)}</h1>"
            head += f'<aside>{side}</aside>' if side else ""
            out.append(f'<section{f" id={chr(34)}{id}{chr(34)}" if id else ""}>{head}\n{body}</section>')
        return "\n".join(out)


def joined(lines):
    """One paragraph of several lines. Japanese and Chinese have no space where a line ends."""
    return re.sub(r"(?<=[\u3000-\u9fff\uff00-\uffef]) (?=[\u3000-\u9fff\uff00-\uffef])", "", " ".join(lines))


def plain(body):
    body = re.sub(r'<kbd class="pc">.*?</kbd>', "", body)
    # Only a tag that starts a line of its own separates words, so "<code>DROP</code>," stays together.
    body = re.sub(r"</?(?:b|code|a|kbd|span)\b[^>]*>", "", body)
    return " ".join(html.unescape(re.sub(r"<[^>]+>", " ", body)).split())


# ----------------------------------------------------------------------------
# All pages, with the list of contents beside them
# ----------------------------------------------------------------------------

class Manual:
    def __init__(self, language):
        self.language = language
        self.folder = TARGET if language == "en" else TARGET / language
        self.images = SOURCE / language / "images"
        self.index, self.links, self.used, self.ids = [], [], set(), set()
        self.home = Page(self, "index")
        self.groups, titles = [], iter(WORDS[language]["groups"])
        for line in (SOURCE / "contents.txt").read_text().splitlines():
            if line.startswith(" "):
                self.groups[-1][1].append(Page(self, line.strip()))
            elif line:
                self.groups.append((next(titles), []))
        self.pages = [self.home, *(page for _, group in self.groups for page in group)]

    def enter(self, page, title, id, text, above, also):
        """Makes a section known to the search and to links."""
        self.ids.add((page.name, id))
        # The first page only lists the others, so it would be found for every word.
        if page is not self.home:
            # Many look for the English word, also in another language.
            self.index.append([title, page.name, id, plain(text), above, *([also.lower()] if self.language != "en" else [])])

    def contents_list(self):
        out = []
        for title, pages in self.groups:
            rows = "".join(
                f'<dt><a href="{page.name}.html">{page.title}</a></dt><dd>'
                + " ".join(f'<a href="{page.name}.html#{section["id"]}">{section["title"]}</a>' for section in page.sections[1:]) + "</dd>"
                for page in pages)
            out.append(f'<div class="group"><h2>{title}</h2><dl>{rows}</dl></div>')
        return "\n".join(out)

    def navigation(self, now):
        out = []
        for title, pages in self.groups:
            rows = ""
            for page in pages:
                here = page is now
                below = "".join(f'<li><a href="#{section["id"]}">{section["title"]}</a></li>' for section in page.sections[1:]) if here else ""
                rows += (f'<li><a href="{page.name}.html"{" aria-current=page" if here else ""}>{page.title}</a>'
                         f"{f'<ul>{below}</ul>' if below else ''}</li>")
            out.append(f"<h2>{title}</h2><ul>{rows}</ul>")
        return "\n".join(out)

    def file(self, page):
        """What the address of a page ends with. The first page has the address of its folder."""
        return "" if page is self.home else f"{page.name}.html"

    def description(self, page, body):
        """The text below the title in the results of a search engine: the first sentences of the page,
        or the ones in words.json, for a page that starts with something else."""
        if text := WORDS[self.language]["descriptions"].get(page.name):
            return text
        # Beside a heading are only menus and keys.
        if first := re.search(r"<p>(.+?)</p>", re.sub(r"<aside>.*?</aside>", "", body, flags=re.DOTALL), re.DOTALL):
            return plain(first[1])
        page.problem("no text that could describe the page")
        return page.title

    def write(self):
        shutil.copytree(self.images, self.folder / "images", dirs_exist_ok=True)
        words = WORDS[self.language]
        up = "" if self.language == "en" else "../"
        folders = {language: up if language == "en" else f"{up}{language}/" for language in LANGUAGES}
        # Search engines want whole addresses, and all languages of a page in each of them.
        addresses = {language: "https://ripgrip.dev/manual/" + ("" if language == "en" else f"{language}/") for language in LANGUAGES}
        for before, page, after in zip([None, *self.pages], self.pages, [*self.pages[1:], None]):
            near = (f'<a href="{before.name}.html" rel="prev">{before.title}</a>' if before else "<span></span>") + (
                f'<a href="{after.name}.html" rel="next">{after.title}</a>' if after else "")
            body = page.render()
            values = {
                **words, "lang": self.language, "up": up, "near": near,
                "title": html.escape(words["manual"] if page is self.home else f"{page.title} – {words['manual']}"),
                "description": html.escape(self.description(page, body)),
                "address": addresses[self.language] + self.file(page),
                "navigation": self.navigation(page),
                "alternates": "\n".join(
                    f'<link rel="alternate" hreflang="{other}" href="{address}{self.file(page)}">'
                    # A reader of any other language gets the English page.
                    for other, address in [*addresses.items(), ("x-default", addresses["en"])]),
                "languages": "\n".join(
                    f'<li><a href="{folder}{page.name}.html" lang="{other}" hreflang="{other}"'
                    f'{" aria-current=true" if other == self.language else ""}>{WORDS[other]["name"]}</a></li>'
                    for other, folder in folders.items()),
                "body": body,
            }
            made = re.sub(r"\{\{([a-z-]+)\}\}", lambda found: values[found[1]], FRAME)
            seen = re.findall(r' id="([^"]+)"', made)
            for id in {id for id in seen if seen.count(id) > 1}:
                page.problem(f"the id {id} is there twice, so links to it lead to the wrong place")
            (self.folder / f"{page.name}.html").write_text(made)
        index = json.dumps(self.index, ensure_ascii=False, separators=(",", ":"))
        (self.folder / "search.js").write_text(f"const INDEX = {index};\n")

        for page, target, id in self.links:
            if (target, id) not in self.ids:
                page.problem(f"the link {target}#{id} leads nowhere")
        for file in sorted(self.images.glob("*.webp")):
            if file.stem.removesuffix("-dark") not in self.used:
                problems.append(f"{self.language}: the picture {file.name} is not used")
        words = sum(len(entry[3].split()) for entry in self.index)
        print(f"{self.language}: {len(self.pages)} pages, {words} words, {len(self.used)} pictures")


wanted = sys.argv[1:] or LANGUAGES
# A page or picture that is gone from the sources must not stay behind.
if not sys.argv[1:]:
    shutil.rmtree(TARGET, ignore_errors=True)
shutil.copytree(SOURCE / "fonts", TARGET / "fonts", dirs_exist_ok=True)
for name in ("style.css", "manual.js", "icon.svg"):
    shutil.copy(SOURCE / name, TARGET)
english = Manual("en")
for manual in (english if language == "en" else Manual(language) for language in wanted):
    if manual is not english:
        for mine, page in zip(manual.pages, english.pages):
            mine.follow(page)
    manual.write()
print("\n".join([*problems, f"{len(problems)} problems"]))
sys.exit(bool(problems))
