import type { BrowserSurfaceRect } from "./browserSurfaceStore";
import { settleFocus } from "./tauriFocus";
import { type PageCover, pageCovers } from "./pageCovers";
import { type PageHole, pageOverlay, pagePicture, type PagePlace, placePage } from "./tauriPages";

/** Without a picture by then, the menu shows over an empty panel rather than behind the page. */
const PICTURE_WAIT_MS = 400;

export interface PagePlacer {
  /** Sends the place of the page when it is not where the page is. */
  readonly update: (active: boolean) => void;
  /** Forgets what was sent, for a page that was just made. */
  readonly again: () => void;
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
    await show(await pagePicture(tabId, PICTURE_WAIT_MS));
    // Closed again in the meantime.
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
    const { x, y, width, height } = box.getBoundingClientRect();
    const area = { x, y, width, height };
    const covers = isActive ? pageCovers(area) : [];
    const holes = pageOverlay() === "holes";
    const stays = covers.every((item) => item.passing || (holes && !item.veil));
    const covered = !stays && standIn === "there";
    const done = send({
      area: toScreen(area),
      shown: isActive,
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
    update: (active) => {
      isActive = active;
      place();
    },
    again: () => {
      sent = "";
      place();
    },
  };
}
