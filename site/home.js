// The big button gets the file for the system of the visitor. Without this, it leads to the list of all files.
const system = [["windows", /Win/], ["macos", /Mac/], ["linux", /Linux/]].find(([, name]) => name.test(navigator.platform));
// An iPad says that it is a Mac, but no Mac has a touch screen.
const isPhone = /Android|iPhone|iPad/.test(navigator.userAgent) || (system?.[0] === "macos" && navigator.maxTouchPoints > 1);
if (system && !isPhone) {
  const files = document.querySelector(`[data-system=${system[0]}]`), file = files.querySelector("a");
  const button = document.querySelector(".button");
  button.href = file.href;
  button.textContent = files.dataset.label;
  document.querySelector(".file").textContent = file.textContent;
  document.body.className = "known";
}

const languages = document.querySelector(".languages");
document.addEventListener("click", (event) => { if (!languages.contains(event.target)) languages.open = false });
languages.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  languages.open = false;
  languages.firstElementChild.focus();
});
