import type { BrowserSurfaceRect } from "./browserSurfaceStore";

/** Something of the app that is drawn over a web page. */
export interface PageCover extends BrowserSurfaceRect {
  /** Of its corners, or 0 when one of them is square. */
  readonly radius: number;
  /** Hints and messages come and go by themselves, so the page should not stop for them. */
  readonly passing: boolean;
  /** Only darkens the page, as behind a dialog. */
  readonly veil: boolean;
}

const PASSING =
  '[data-slot="tooltip-popup"], [data-slot="toast-portal"], [role="tooltip"], [data-over-page]';
const APP_ROOT_ID = "root";
/** Longer movements, such as the time a message has left, do not change where something is. */
const LONGEST_MOVE_MS = 1000;
const MOVES = ["transitionrun", "transitionend", "animationstart", "animationend"] as const;

/** Parts of the panel itself that are drawn over the page, such as the find bar. */
const inPanel = new Set<Element>();
const watchers = new Set<() => void>();

/** For the `ref` of an element that is drawn over a web page and is not in a portal. */
export function overPage(element: Element | null): (() => void) | undefined {
  if (!element) return undefined;
  const tell = () => {
    for (const watcher of watchers) watcher();
  };
  element.setAttribute("data-over-page", "");
  inPanel.add(element);
  tell();
  return () => {
    inPanel.delete(element);
    tell();
  };
}

function opacityOf(color: string): number {
  if (color === "transparent") return 0;
  const alpha =
    /\/\s*([\d.]+)(%?)\s*\)$/.exec(color) ?? /^rgba\(.*,\s*([\d.]+)(%?)\s*\)$/.exec(color);
  return alpha ? Number(alpha[1]) / (alpha[2] ? 100 : 1) : 1;
}

/** Whether an element draws anything itself. */
function draws(style: CSSStyleDeclaration): boolean {
  return (
    opacityOf(style.backgroundColor) > 0 ||
    style.backgroundImage !== "none" ||
    style.backdropFilter !== "none" ||
    (style.borderTopStyle !== "none" && Number.parseFloat(style.borderTopWidth) > 0)
  );
}

/** A round hole may only leave out what the element leaves out, so its smallest corner counts. */
function radiusOf(style: CSSStyleDeclaration, rect: DOMRect): number {
  const half = Math.min(rect.width, rect.height) / 2;
  const corners = [
    style.borderTopLeftRadius,
    style.borderTopRightRadius,
    style.borderBottomLeftRadius,
    style.borderBottomRightRadius,
  ].map((corner) => (corner.endsWith("%") ? 0 : Number.parseFloat(corner) || 0));
  return Math.min(half, ...corners);
}

function collect(element: Element, area: BrowserSurfaceRect, covers: PageCover[]): void {
  const style = getComputedStyle(element);
  if (style.display === "none" || style.opacity === "0") return;
  if (style.visibility === "visible" && draws(style)) {
    const rect = element.getBoundingClientRect();
    const beside =
      rect.width <= 0 ||
      rect.height <= 0 ||
      rect.left >= area.x + area.width ||
      rect.right <= area.x ||
      rect.top >= area.y + area.height ||
      rect.bottom <= area.y;
    if (!beside) {
      const { x, y, width, height } = rect;
      const wide = width >= window.innerWidth && height >= window.innerHeight;
      covers.push({
        x,
        y,
        width,
        height,
        radius: radiusOf(style, rect),
        passing: element.closest(PASSING) !== null,
        veil: wide && element.childElementCount === 0 && opacityOf(style.backgroundColor) < 1,
      });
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

/** With their whole size, also the part beside the page, so that round corners stay in place. */
export function pageCovers(area: BrowserSurfaceRect): PageCover[] {
  const covers: PageCover[] = [];
  for (const element of [...portals(), ...inPanel]) collect(element, area, covers);
  return covers;
}

const isMoving = (element: Element): boolean =>
  element.getAnimations({ subtree: true }).some((animation) => {
    const end = Number(animation.effect?.getComputedTiming().endTime ?? 0);
    return animation.playState === "running" && end <= LONGEST_MOVE_MS;
  });

/** Calls back in the next frame after something over the page changed, and while it moves. */
export function watchPageCovers(changed: () => void): () => void {
  let frame = 0;
  const later = () => {
    if (frame !== 0) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      changed();
      // A menu grows into its place, and is smaller while it does.
      if ([...portals(), ...inPanel].some(isMoving)) later();
    });
  };
  const inside = new MutationObserver(later);
  const follow = () => {
    inside.disconnect();
    for (const element of [...portals(), ...inPanel]) {
      inside.observe(element, {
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
  watchers.add(follow);
  follow();
  // A dialog is invisible at first, and starts to appear without any other change.
  const moved = (event: Event) => {
    const element = event.target;
    if (!(element instanceof Element)) return;
    if (!element.closest(`#${APP_ROOT_ID}`) || element.closest("[data-over-page]")) later();
  };
  for (const kind of MOVES) document.addEventListener(kind, moved, true);
  return () => {
    cancelAnimationFrame(frame);
    inside.disconnect();
    outside.disconnect();
    watchers.delete(follow);
    for (const kind of MOVES) document.removeEventListener(kind, moved, true);
  };
}
