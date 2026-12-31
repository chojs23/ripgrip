// The download for the system of the visitor stands out. Without this, all look the same.
const system = [["windows", /Win/], ["macos", /Mac/], ["linux", /Linux/]].find(([, name]) => name.test(navigator.platform));
if (system && !/Android|iPhone|iPad/.test(navigator.userAgent)) document.body.dataset.system = system[0];

const languages = document.querySelector(".languages");
document.addEventListener("click", (event) => { if (!languages.contains(event.target)) languages.open = false });
languages.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  languages.open = false;
  languages.firstElementChild.focus();
});
