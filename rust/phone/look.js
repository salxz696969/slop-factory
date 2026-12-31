// The look that is chosen in the window: its colors, light or dark, keys and corners. This runs before the page is drawn,
// so that the last known look is there from the first picture on.
(() => {
  const KEPT = "slop-look";
  const light = matchMedia("(prefers-color-scheme: light)");
  let look;

  function wear() {
    if (!look?.dark) return;
    const root = document.documentElement;
    const isLight = look.mode === "light" || (look.mode === "system" && light.matches);
    root.classList.toggle("light", isLight);
    root.dataset.keys = look.keys;
    root.dataset.corners = look.corners;
    root.classList.toggle("no-sloppy", !look.mascot);
    const colors = isLight ? look.light : look.dark;
    for (const [name, color] of Object.entries(colors)) root.style.setProperty(`--${name}`, color);
    document.querySelector('meta[name="theme-color"]')?.setAttribute("content", colors.ground);
  }

  try {
    look = JSON.parse(localStorage.getItem(KEPT) ?? "null");
  } catch {
    look = undefined;
  }
  wear();
  light.addEventListener("change", wear);

  window.slopLook = (next) => {
    if (!next?.dark) return;
    look = next;
    localStorage.setItem(KEPT, JSON.stringify(next));
    wear();
  };
})();
