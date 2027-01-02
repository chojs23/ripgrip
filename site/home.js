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

// The film of the app takes the place of its picture. The picture is the moment at which the film begins, so nothing jumps.
const START = 9.1;
if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const video = Object.assign(document.createElement("video"), { muted: true, loop: true, playsInline: true, controls: true });
  video.setAttribute("aria-label", "A query and its 100,000 rows in ripgrip");
  const load = () => {
    video.classList.remove("runs");
    video.src = `film/${dark.matches ? "dark" : "light"}.mp4#t=${START}`;
    video.play().catch(() => {});
  };
  video.addEventListener("playing", () => video.classList.add("runs"));
  dark.addEventListener("change", load);
  document.querySelector(".film").append(video);
  load();
}
