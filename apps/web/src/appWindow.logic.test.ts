import { describe, expect, it } from "vite-plus/test";

import {
  claimAppWindow,
  closeProjectTab,
  emptyAppWindow,
  LAPTOP_TAB_KEY,
  type SavedAppWindows,
  withLaptopTab,
} from "./appWindow.logic";

const NOW = 1_000_000_000;
const claim = (saved: SavedAppWindows, liveIds: string[] = [], ownId: string | null = null) =>
  claimAppWindow({ saved, ownId, newId: "new", liveIds: new Set(liveIds), now: NOW });

describe("claimAppWindow", () => {
  it("brings back the windows that were closed together, one per opened window", () => {
    const saved: SavedAppWindows = {
      early: { ...emptyAppWindow(["early"]), closedAt: NOW - 900_000 },
      shop: { ...emptyAppWindow(["shop"]), closedAt: NOW - 400_000 },
      blog: {
        ...emptyAppWindow(["blog"]),
        paths: { blog: "/env/thread" },
        closedAt: NOW - 390_000,
      },
    };
    const first = claim(saved);
    expect(first).toMatchObject({ id: "shop", isNew: false });
    expect(Object.keys(first.windows)).toEqual(["shop", "blog"]);

    const second = claim(first.windows, ["shop"]);
    expect(second.windows[second.id]).toEqual({
      ...emptyAppWindow(["blog"]),
      paths: { blog: "/env/thread" },
    });
    expect(claim(second.windows, ["shop", "blog"])).toMatchObject({ id: "new", isNew: true });
  });

  it("brings back only the windows that were still open when the computer stopped", () => {
    const { windows } = claim({
      open: emptyAppWindow(["open"]),
      closed: { ...emptyAppWindow(["closed"]), closedAt: NOW - 1_000 },
    });
    expect(Object.keys(windows)).toEqual(["open"]);
  });

  it("keeps a window through a reload and gives a duplicated one its own entry", () => {
    const saved: SavedAppWindows = { a: { ...emptyAppWindow(["shop"]), closedAt: NOW } };
    expect(claim(saved, [], "a").windows).toEqual({ a: emptyAppWindow(["shop"]) });
    const copy = claim({ a: emptyAppWindow(["shop"]) }, ["a"], "a");
    expect(copy).toMatchObject({ id: "new", isNew: false });
    expect(copy.windows["new"]?.projectKeys).toEqual(["shop"]);
  });
});

describe("withLaptopTab", () => {
  it("keeps the laptop tab first, once, in every window", () => {
    expect(withLaptopTab([])).toEqual([LAPTOP_TAB_KEY]);
    expect(withLaptopTab(["a", LAPTOP_TAB_KEY, "b", "a"])).toEqual([LAPTOP_TAB_KEY, "a", "b"]);
  });
});

describe("closeProjectTab", () => {
  it("moves to the neighbour only when the tab on screen closes", () => {
    const tabs = ["a", "b", "c"];
    expect(closeProjectTab({ tabs, activeKey: "b", key: "b" }).activeKey).toBe("c");
    expect(closeProjectTab({ tabs, activeKey: "c", key: "c" }).activeKey).toBe("b");
    expect(closeProjectTab({ tabs, activeKey: "a", key: "c" }).activeKey).toBe("a");
    expect(closeProjectTab({ tabs: ["a"], activeKey: "a", key: "a" })).toEqual({
      tabs: [],
      activeKey: null,
    });
  });
});
