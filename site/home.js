// The big button gets the file for the system of the visitor. Without this, it leads to the list of all files.
const system = [["Windows", /Win/], ["macOS", /Mac/], ["Linux", /Linux/]].find(([, name]) => name.test(navigator.platform))?.[0];
// An iPad says that it is a Mac, but no Mac has a touch screen.
const isPhone = /Android|iPhone|iPad/.test(navigator.userAgent) || (system === "macOS" && navigator.maxTouchPoints > 1);
if (system && !isPhone) {
  const file = document.querySelector(`[data-system=${system}] a`);
  const button = document.querySelector(".button");
  button.href = file.href;
  button.textContent = `Download for ${system}`;
  document.querySelector(".file").textContent = file.textContent;
  document.body.className = "known";
}
