import type { BrowserSurfaceRect } from "./browserSurfaceStore";

/** Something of the app that is drawn over a web page. */
export interface PageCover extends BrowserSurfaceRect {
  /** Hints and messages come and go by themselves, so the page should not stop for them. */
  readonly passing: boolean;
}

const PASSING = '[data-slot="tooltip-popup"], [data-slot="toast-portal"], [role="tooltip"]';
const APP_ROOT_ID = "root";

function isSeeThrough(color: string): boolean {
  return color === "transparent" || /(?:,\s*|\/\s*)0(?:\.0+)?%?\)$/.test(color);
}

/** Whether an element draws anything itself. */
function draws(style: CSSStyleDeclaration): boolean {
  return (
    !isSeeThrough(style.backgroundColor) ||
    style.backgroundImage !== "none" ||
    style.backdropFilter !== "none" ||
    (style.borderTopStyle !== "none" && Number.parseFloat(style.borderTopWidth) > 0)
  );
}

function collect(element: Element, area: BrowserSurfaceRect, covers: PageCover[]): void {
  const style = getComputedStyle(element);
  if (style.display === "none" || style.opacity === "0") return;
  if (style.visibility === "visible" && draws(style)) {
    const rect = element.getBoundingClientRect();
    const x = Math.max(area.x, rect.left);
    const y = Math.max(area.y, rect.top);
    const width = Math.min(area.x + area.width, rect.right) - x;
    const height = Math.min(area.y + area.height, rect.bottom) - y;
    if (width > 0 && height > 0) {
      covers.push({ x, y, width, height, passing: element.closest(PASSING) !== null });
      return;
    }
  }
  for (const child of element.children) collect(child, area, covers);
}

/** Menus, dialogs and messages are outside the app's root, at the end of the page. */
const portals = (): Element[] =>
  Array.from(document.body.children).filter(
    (element) => element.id !== APP_ROOT_ID && !["SCRIPT", "STYLE"].includes(element.tagName),
  );

export function pageCovers(area: BrowserSurfaceRect): PageCover[] {
  const covers: PageCover[] = [];
  for (const portal of portals()) collect(portal, area, covers);
  return covers;
}

/** Calls back in the next frame after something outside the app's root changed. */
export function watchPageCovers(changed: () => void): () => void {
  let frame = 0;
  const later = () => {
    if (frame !== 0) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      changed();
    });
  };
  const inside = new MutationObserver(later);
  const follow = () => {
    inside.disconnect();
    for (const portal of portals()) {
      inside.observe(portal, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["style", "class", "hidden", "data-open", "data-closed"],
      });
    }
    later();
  };
  const outside = new MutationObserver(follow);
  outside.observe(document.body, { childList: true });
  follow();
  // A menu grows into its place, and is smaller while it does.
  const ended = (event: Event) => {
    if (event.target instanceof Element && !event.target.closest(`#${APP_ROOT_ID}`)) later();
  };
  document.addEventListener("transitionend", ended, true);
  document.addEventListener("animationend", ended, true);
  return () => {
    cancelAnimationFrame(frame);
    inside.disconnect();
    outside.disconnect();
    document.removeEventListener("transitionend", ended, true);
    document.removeEventListener("animationend", ended, true);
  };
}
