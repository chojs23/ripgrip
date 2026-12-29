"""Makes the pages of the manual: python3 manual/source/build.py

Every name of a button, menu or shortcut in the texts is compared with the app itself. So a
page that no longer fits the app stops the build instead of misleading its reader.
"""
import html
import json
import re
import sys
from pathlib import Path

SOURCE = Path(__file__).resolve().parent
TARGET = SOURCE.parent
APP = TARGET.parent / "crates/ripgrip-app"
TITLE = "ripgrip manual"
problems = []


def problem(page, text):
    problems.append(f"{page}: {text}")


# ----------------------------------------------------------------------------
# What the app calls its buttons, menus and keys
# ----------------------------------------------------------------------------

# The names of databases, abbreviations and signs are the same in every language, so nobody translates them.
SAME = {"+", "?", "SQL", "TLS", "URL"}
LABELS = {text.removesuffix("…") for text in json.loads((APP / "assets/languages/ko.json").read_text())["texts"]}
LABELS |= SAME | set(re.findall(r'=> "([A-Z][^"]+)"', (APP.parent / "ripgrip-db/src/checkup.rs").read_text()))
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
            menus.setdefault(now, set()).add((menu or entry).removesuffix("…"))
    return menus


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


MENUS = read_menus()
KEYS = {area: read_keys(code) for area, code in RUST.items()}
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

WORDS = (
    "SELECT FROM WHERE JOIN LEFT ON AND OR NOT IN AS GROUP BY ORDER HAVING LIMIT INSERT INTO VALUES UPDATE SET DELETE CREATE "
    "TABLE INDEX DROP ALTER ADD COLUMN NULL IS BETWEEN CASE WHEN THEN ELSE END DESC ASC WITH USE SHOW EXPLAIN BEGIN COMMIT "
    "ROLLBACK DISTINCT UNION ALL PRIMARY KEY REFERENCES DEFAULT TRUNCATE CONCURRENTLY"
).split()
SQL = re.compile(
    r"(?P<comment>--.*)|(?P<string>'[^']*'|\"[^\"]*\")|(?P<number>\b\d+(?:\.\d+)?\b)"
    rf"|(?P<keyword>\b(?:{'|'.join(WORDS)})\b)|(?P<function>\b[a-z_]+(?=\())"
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
    def __init__(self, name):
        self.name = name
        lines = (SOURCE / f"pages/{name}.md").read_text().rstrip().split("\n")
        self.title, self.line = lines[0].removeprefix("# "), lines[1]
        self.sections = [{"title": self.title, "id": "", "lines": []}]
        fenced = False
        for line in lines[2:]:
            fenced ^= line.startswith("```")
            if line.startswith("## ") and not fenced:
                title, _, id = line[3:].partition(" #")
                id = id or re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")
                self.sections.append({"title": title, "id": id, "lines": []})
            else:
                self.sections[-1]["lines"].append(line)

    def label(self, text):
        if text.removesuffix("…") not in LABELS:
            problem(self.name, f"the app has no “{text}”")
        return html.escape(text)

    def command(self, id):
        if id.startswith("="):
            mac, _, other = id[1:].partition("|")
            return keys(mac, other or mac)
        if id not in COMMANDS or not any(COMMANDS[id][1:]):
            problem(self.name, f"no shortcut {id}")
            return ""
        return keys(*COMMANDS[id][1:])

    def link(self, text, target):
        if target.startswith("https:"):
            return f'<a href="{target}">{text}</a>'
        page, _, id = target.partition("#")
        links.append((self.name, page or self.name, id))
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
            # Only macOS has a menu with the name of the app.
            other = self.side("menu", text.replace("ripgrip", "File", 1)).replace("<p>", '<p class="pc">')
            return self.path(kind, text).replace("<p>", '<p class="mac">') + other
        return self.path(kind, text)

    def path(self, kind, text):
        first, *rest = text.split(" > ")
        if kind == "menu":
            for one in rest:
                if one.removesuffix("…") not in MENUS.get(first, ()):
                    problem(self.name, f"no “{one}” in the menu {first}")
        else:
            rest = [self.label(one) for one in rest]
        return f"<p>{' <i>›</i> '.join([first, *rest])}</p>"

    def picture(self, alt, name):
        file = TARGET / f"images/{name}.webp"
        used.add(name)
        if not file.exists():
            problem(self.name, f"no picture {name}")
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
            made = [f"<tr><td>{html.escape(label)}</td><td>{keys(mac, other)}</td></tr>"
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
                    problem(self.name, f"the picture {found[2]} comes before the text")
                out.append(self.picture(*found.groups()))
            elif line.startswith("```"):
                while lines[at] != "```":
                    at += 1
                out.append(code(lines[start + 1:at], line == "```sql"))
                at += 1
            elif found := re.fullmatch(r"\{\{shortcuts (\w+)\}\}", line):
                out.append(self.shortcuts()[found[1]])
            elif line == "{{contents}}":
                out.append(contents_list())
            else:
                while at < len(lines) and lines[at] and not lines[at].startswith(("![", "```", "{{")):
                    at += 1
                part = lines[start:at]
                if line.startswith("|"):
                    out.append(self.table(part))
                elif line.startswith(("- ", "1. ")):
                    tag = "ul" if line.startswith("- ") else "ol"
                    items = re.split(r"\n(?:- |\d+\. )", "\n" + "\n".join(part))[1:]
                    out.append(f"<{tag}>" + "".join(f"<li>{self.inline(' '.join(item.split()))}</li>" for item in items) + f"</{tag}>")
                elif line.startswith(": "):
                    out.append(f'<p class="note">{self.inline(" ".join(part)[2:])}</p>')
                elif at - start > 1 and part[1].startswith(": "):
                    term, id = line, re.sub(r"[^a-z0-9]+", "-", line.lower()).strip("-")
                    text = " ".join(part[1:])[2:]
                    index.append([term, self.name, id, plain(self.inline(text)), self.title])
                    ids.add((self.name, id))
                    out.append(f'<dl><dt id="{id}">{self.inline(term)}</dt><dd>{self.inline(text)}</dd></dl>')
                else:
                    out.append(f"<p>{self.inline(' '.join(part))}</p>")
        return "".join(side), "\n".join(out)

    def render(self):
        out = []
        for number, section in enumerate(self.sections):
            side, body = self.blocks(section["lines"])
            body = re.sub(r"</dl>\s*<dl>", "", body)
            id = section["id"]
            ids.add((self.name, id))
            # The first page only lists the others, so it would be found for every word.
            if self.name != "index":
                index.append([section["title"], self.name, id, plain(body if number else self.line + " " + body), "" if not number else self.title])
            head = f"<h1>{self.inline(self.title)}</h1><p>{self.inline(self.line)}</p>" if not number else f"<h2>{self.inline(section['title'])}</h2>"
            head += f'<aside>{side}</aside>' if side else ""
            out.append(f'<section{f" id={chr(34)}{id}{chr(34)}" if id else ""}>{head}\n{body}</section>')
        return "\n".join(out)


def plain(body):
    body = re.sub(r'<kbd class="pc">.*?</kbd>', "", body)
    # Only a tag that starts a line of its own separates words, so "<code>DROP</code>," stays together.
    body = re.sub(r"</?(?:b|code|a|kbd|span)\b[^>]*>", "", body)
    return " ".join(html.unescape(re.sub(r"<[^>]+>", " ", body)).split())


# ----------------------------------------------------------------------------
# All pages, with the list of contents beside them
# ----------------------------------------------------------------------------

def read_contents():
    groups = []
    for line in (SOURCE / "contents.txt").read_text().splitlines():
        if line.startswith(" "):
            groups[-1][1].append(Page(line.strip()))
        elif line:
            groups.append((line, []))
    return groups


def contents_list():
    out = []
    for title, pages in groups:
        rows = "".join(f'<dt><a href="{page.name}.html">{page.title}</a></dt><dd>{page.inline(page.line)}</dd>' for page in pages)
        out.append(f'<div class="group"><h2>{title}</h2><dl>{rows}</dl></div>')
    return "\n".join(out)


def navigation(now):
    out = []
    for title, pages in groups:
        rows = ""
        for page in pages:
            here = page is now
            below = "".join(f'<li><a href="#{section["id"]}">{section["title"]}</a></li>' for section in page.sections[1:]) if here else ""
            rows += (f'<li><a href="{page.name}.html"{" aria-current=page" if here else ""}>{page.title}</a>'
                     f"{f'<ul>{below}</ul>' if below else ''}</li>")
        out.append(f"<h2>{title}</h2><ul>{rows}</ul>")
    return "\n".join(out)


FRAME = (SOURCE / "page.html").read_text()
index, links, used, ids = [], [], set(), set()
groups = read_contents()
pages = [page for _, group in groups for page in group]
home = Page("index")

for place, page in enumerate([home, *pages]):
    around = [home, *pages, None]
    before, after = around[place - 1] if place else None, around[place + 1]
    near = (f'<a href="{before.name}.html" rel="prev">{before.title}</a>' if before else "<span></span>") + (
        f'<a href="{after.name}.html" rel="next">{after.title}</a>' if after else "")
    title = TITLE if page is home else f"{page.title} – {TITLE}"
    made = FRAME
    for name, value in (
        ("title", html.escape(title)), ("description", html.escape(plain(page.inline(page.line)))), ("name", page.name),
        ("navigation", navigation(page)), ("near", near), ("body", page.render()),
    ):
        made = made.replace("{{" + name + "}}", value)
    seen = re.findall(r' id="([^"]+)"', made)
    for id in {id for id in seen if seen.count(id) > 1}:
        problem(page.name, f"the id {id} is there twice, so links to it lead to the wrong place")
    (TARGET / f"{page.name}.html").write_text(made)

(TARGET / "search.js").write_text("const INDEX = " + json.dumps(index, ensure_ascii=False, separators=(",", ":")) + ";\n")

for page, target, id in links:
    if (target, id) not in ids:
        problem(page, f"the link {target}#{id} leads nowhere")
for file in sorted((TARGET / "images").glob("*.webp")):
    name = file.stem.removesuffix("-dark")
    if name not in used:
        problem("images", f"{file.name} is not used")
for text in problems:
    print(text)
words = sum(len(entry[3].split()) for entry in index)
print(f"{len(pages) + 1} pages, {words} words, {len(used)} pictures, {len(problems)} problems")
sys.exit(bool(problems))
