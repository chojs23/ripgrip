// Runs before the page is drawn, so the keys of the wrong system never show up first.
const root = document.documentElement;
const isMac = /Mac|iPhone|iPad/.test(navigator.platform);
const remember = (value) => { try { localStorage.keys = value } catch { /* A browser can forbid it for files. */ } };
const remembered = () => { try { return localStorage.keys } catch { return undefined } };
root.dataset.keys = remembered() || (isMac ? "mac" : "pc");

document.addEventListener("DOMContentLoaded", () => {
  const nav = document.querySelector("nav");
  const search = document.getElementById("nav-search");
  const found = document.getElementById("nav-found");
  const pages = document.getElementById("nav-pages");
  const open = document.getElementById("nav-open");

  for (const button of document.querySelectorAll(".switch button")) {
    button.onclick = () => { root.dataset.keys = button.value; remember(button.value) };
  }
  // The other language has the same sections.
  const language = nav.querySelector(".language");
  language.onclick = () => { language.hash = location.hash };
  open.onclick = () => {
    const isOpen = nav.toggleAttribute("data-open");
    open.setAttribute("aria-expanded", isOpen);
  };
  const here = nav.querySelector("[aria-current]");
  if (here && here.offsetTop > nav.clientHeight - 120) nav.scrollTop = here.offsetTop - 120;

  // The end of a page cannot scroll to the top, and a short page does not scroll at all. A section that
  // is asked for is therefore marked here and in the list, or a click would seem to do nothing.
  const items = [...nav.querySelectorAll("li li a")];
  const section = (item) => document.getElementById(item.hash.slice(1));
  let askedAt;
  const show = (now) => {
    for (const item of items) item.toggleAttribute("data-now", item === now);
  };
  const ask = () => {
    const item = items.find((item) => item.hash === location.hash);
    if (!item) return;
    show(item);
    askedAt = scrollY;
    section(item).querySelector("h2").animate(
      [{ backgroundColor: "var(--mark)" }, { backgroundColor: "var(--mark)", offset: .5 }, { backgroundColor: "transparent" }], 1800);
  };
  // The line that decides moves down the window as the page scrolls, so the last sections get their turn too.
  const follow = () => {
    if (scrollY === askedAt) return;
    askedAt = undefined;
    const line = 60 + (innerHeight - 60) * scrollY / Math.max(1, root.scrollHeight - innerHeight);
    show(items.findLast((item) => section(item).getBoundingClientRect().top <= line));
  };
  // A second click on the same item changes no address, so the click counts and not only the new address.
  for (const item of items) item.addEventListener("click", () => setTimeout(ask));
  addEventListener("hashchange", ask);
  addEventListener("load", ask);
  addEventListener("scroll", follow, { passive: true });

  // Every word has to be there. A hit in the title of a section counts more than one in its text.
  const look = (text) => {
    // "indexes" also finds "index", and "patterns" finds "pattern".
    const words = text.toLowerCase().split(/\s+/).filter(Boolean).map((word) => word.replace(/(?<=\w{3})(?<=x|sh|ch)es$|(?<=\w{3})(?<!s)s$/, ""));
    const hits = [];
    for (const [title, page, id, body, above, also = ""] of INDEX) {
      const [name, all] = [title.toLowerCase(), `${title} ${above} ${body} ${also}`.toLowerCase()];
      if (!words.every((word) => all.includes(word))) continue;
      let score = 0;
      for (const word of words) {
        score += name.startsWith(word) ? 8 : name.includes(word) ? 5 : above.toLowerCase().includes(word) ? 2 : 1;
      }
      hits.push({ title, page, id, body, above, score });
    }
    return [hits.sort((a, b) => b.score - a.score).slice(0, 14), words];
  };

  const marked = (text, words) => {
    const out = document.createElement("span");
    const at = Math.max(0, text.toLowerCase().indexOf(words[0]));
    const start = at > 40 ? text.lastIndexOf(" ", at - 25) + 1 : 0;
    const part = (start ? "… " : "") + text.slice(start, start + 110) + (text.length > start + 110 ? " …" : "");
    const pattern = new RegExp(`(${words.map((word) => word.replace(/[^\w\s]/g, "\\$&")).join("|")})`, "gi");
    part.split(pattern).forEach((piece, index) => {
      if (index % 2 === 0) return out.append(piece);
      out.append(Object.assign(document.createElement("mark"), { textContent: piece }));
    });
    return out;
  };

  search.oninput = () => {
    const [hits, words] = look(search.value);
    pages.hidden = words.length > 0;
    found.hidden = !words.length;
    found.replaceChildren(...hits.map((hit, index) => {
      const link = document.createElement("a");
      link.href = `${hit.page}.html${hit.id ? `#${hit.id}` : ""}`;
      const title = document.createElement("b");
      title.textContent = hit.above ? `${hit.above}: ${hit.title}` : hit.title;
      link.append(title, marked(hit.body, words));
      link.toggleAttribute("data-on", index === 0);
      // The hit can be on this page, which then stays as it is.
      link.onclick = () => { search.value = ""; search.oninput(); nav.removeAttribute("data-open") };
      return link;
    }));
    if (words.length && !hits.length) found.textContent = found.dataset.nothing;
  };

  search.onkeydown = (event) => {
    if (event.key === "Escape") { search.value = ""; search.oninput(); return }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const links = [...found.querySelectorAll("a")];
    const now = links.findIndex((link) => link.hasAttribute("data-on"));
    if (event.key === "Enter" && links[now]) { links[now].click() }
    if (!step || !links.length) return;
    event.preventDefault();
    links[now].removeAttribute("data-on");
    const next = links[(now + step + links.length) % links.length];
    next.setAttribute("data-on", "");
    next.scrollIntoView({ block: "nearest" });
  };

  document.addEventListener("keydown", (event) => {
    if (event.key !== "/" || event.target.closest("input") || event.metaKey || event.ctrlKey) return;
    event.preventDefault();
    search.focus();
  });
});
