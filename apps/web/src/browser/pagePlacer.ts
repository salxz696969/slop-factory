import type { BrowserSurfaceRect } from "./browserSurfaceStore";
import { settleFocus } from "./tauriFocus";
import { type PageCover, pageCovers } from "./pageCovers";
import { type PageHole, pageOverlay, pagePicture, type PagePlace, placePage } from "./tauriPages";

/** Without a picture by then, the menu shows over an empty panel rather than behind the page. */
const PICTURE_WAIT_MS = 400;

export interface PagePlacer {
  /**
   * Sends the place of the page when it is not where the page is. `width` is how wide the page of a
   * device preview takes itself to be, however small it is drawn; null for one that fills the panel.
   */
  readonly update: (active: boolean, width: number | null) => void;
  /** Forgets what was sent, for a page that was just made. */
  readonly again: () => void;
  /** Lets go of the picture, also of one that is still on its way. */
  readonly dispose: () => void;
}

/** From the units of the page to pixels of the screen. */
export function toScreen(rect: BrowserSurfaceRect): BrowserSurfaceRect {
  const scale = window.devicePixelRatio;
  const x = Math.round(rect.x * scale);
  const y = Math.round(rect.y * scale);
  return {
    x,
    y,
    width: Math.round((rect.x + rect.width) * scale) - x,
    height: Math.round((rect.y + rect.height) * scale) - y,
  };
}

function overlap(one: BrowserSurfaceRect, other: BrowserSurfaceRect): BrowserSurfaceRect {
  const x = Math.max(one.x, other.x);
  const y = Math.max(one.y, other.y);
  return {
    x,
    y,
    width: Math.max(0, Math.min(one.x + one.width, other.x + other.width) - x),
    height: Math.max(0, Math.min(one.y + one.height, other.y + other.height) - y),
  };
}

/** Which part of a page shows in its panel, and how many pixels of the screen one of its own has. */
export function pageArea(
  page: BrowserSurfaceRect,
  panel: BrowserSurfaceRect,
  width: number | null,
): Pick<PagePlace, "area" | "page" | "scale"> {
  const whole = toScreen(page);
  return {
    area: overlap(whole, toScreen(panel)),
    page: whole,
    // From the rounded width, so that a page of 1280 pixels never takes itself for one of 1279.
    scale: width === null ? window.devicePixelRatio : whole.width / width,
  };
}

/** Calls back when the window comes to a screen with another scaling. */
export function onScreenScale(changed: () => void): () => void {
  let query: MediaQueryList;
  const follow = () => {
    query = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
    query.addEventListener("change", again, { once: true });
  };
  const again = () => {
    follow();
    changed();
  };
  follow();
  return () => query.removeEventListener("change", again);
}

const toHole = (cover: PageCover): PageHole => ({
  ...toScreen(cover),
  radius: Math.round(cover.radius * window.devicePixelRatio),
});

/**
 * Keeps a real page over `box`. The page is a window of its own above the app, so whatever the app
 * draws there is behind it. A menu gets a hole in the page. A dialog also darkens the page, which a
 * hole cannot do, so `picture` stands in for the page as soon as it is there. With the option
 * `--overlay picture` it does so for menus as well.
 */
export function createPagePlacer(
  tabId: string,
  box: HTMLElement,
  picture: HTMLImageElement,
): PagePlacer {
  let isActive = false;
  let ownWidth: number | null = null;
  let sent = "";
  let standIn: "none" | "coming" | "there" = "none";

  const send = async (place: PagePlace): Promise<void> => {
    const written = JSON.stringify(place);
    if (written === sent) return;
    sent = written;
    await placePage(tabId, place).catch(() => {
      sent = "";
    });
  };

  const show = async (png: Blob | null): Promise<void> => {
    if (picture.src) URL.revokeObjectURL(picture.src);
    picture.hidden = png === null;
    if (png === null) {
      picture.removeAttribute("src");
      return;
    }
    picture.src = URL.createObjectURL(png);
    await picture.decode().catch(() => undefined);
  };

  const cover = async (): Promise<void> => {
    standIn = "coming";
    const png = await pagePicture(tabId, PICTURE_WAIT_MS);
    // Closed again in the meantime, the menu or the whole tab.
    if (standIn !== "coming") return;
    await show(png);
    if (standIn !== "coming") return show(null);
    standIn = "there";
    place();
  };

  const uncover = async (back: Promise<void>): Promise<void> => {
    standIn = "none";
    await back;
    // The page is drawn again before the picture behind it goes.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (standIn === "none") void show(null);
      }),
    );
  };

  function place(): void {
    const rect = box.getBoundingClientRect();
    // The page is not in this document, so nothing of it cuts off what is outside the panel.
    const panel = box.closest("[data-preview-viewport]")?.getBoundingClientRect() ?? rect;
    const where = pageArea(rect, panel, ownWidth);
    const shown = isActive && where.area.width > 0 && where.area.height > 0;
    const covers = shown ? pageCovers(overlap(rect, panel)) : [];
    const holes = pageOverlay() === "holes";
    const stays = covers.every((item) => item.passing || (holes && !item.veil));
    const covered = !stays && standIn === "there";
    const done = send({
      ...where,
      shown,
      covered,
      holes: covered
        ? []
        : covers.filter((item) => item.passing || (holes && !item.veil)).map(toHole),
    });
    if (isActive) settleFocus(tabId);
    if (!stays && standIn === "none") void cover();
    if (stays && standIn !== "none") void uncover(done);
  }

  return {
    update: (active, width) => {
      isActive = active;
      ownWidth = width;
      place();
    },
    again: () => {
      sent = "";
      place();
    },
    dispose: () => {
      standIn = "none";
      void show(null);
    },
  };
}
