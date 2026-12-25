import { afterEach, expect, it, vi } from "vite-plus/test";

import { pageArea } from "./pagePlacer";

afterEach(() => vi.unstubAllGlobals());

const panel = { x: 800, y: 100, width: 640, height: 700 };

it("keeps the real page of a preview inside the panel and at its own width", () => {
  vi.stubGlobal("window", { devicePixelRatio: 1.25 });
  const fills = pageArea(panel, panel, null);
  expect(fills).toEqual({ area: fills.page, page: fills.page, scale: 1.25 });

  // 1280 wide in a panel of 640, partly scrolled out at the left and below.
  const page = { x: 780, y: 300, width: 559.36, height: 600 };
  const { area, page: whole, scale } = pageArea(page, panel, 1280);
  expect(area).toEqual({ x: 1000, y: 375, width: 674, height: 625 });
  expect(whole).toEqual({ x: 975, y: 375, width: 699, height: 750 });
  expect(whole.width / scale).toBe(1280);

  expect(pageArea({ ...page, x: 1500 }, panel, 1280).area.width).toBe(0);
});
