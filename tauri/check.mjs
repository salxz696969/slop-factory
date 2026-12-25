#!/usr/bin/env node
// Checks the Tauri version without Windows: the real server and web app with a stand-in for the
// window (`shell.mjs`). Build both first: `cargo build` in rust/, `vp build` in apps/web.
//   node tauri/check.mjs [folder for pictures]
import * as NodeAssert from "node:assert/strict";
import * as NodeHttp from "node:http";
import * as NodePath from "node:path";
import { openShell, startServer, until } from "./shell.mjs";

const PORT = Number(process.env.PORT ?? 16900);
const pictures = process.argv[2];
const strange = `http://localhost:${PORT + 1}`;

const server = await startServer(PORT);
/** Somebody else's website, which looks at what it is asked for. */
const website = NodeHttp.createServer((request, response) => {
  response.setHeader("content-type", "text/html");
  response.end(`<title>Strange</title><h1>${new URL(request.url, strange).pathname}</h1>`);
}).listen(PORT + 1);

const shell = await openShell({ server });
const { app, tell } = shell;
app.setDefaultTimeout(5_000);
const wrong = [];
app.on("pageerror", (error) => wrong.push(error.message));

const place = () => shell.shown()?.[1].place;
const tab = () => shell.shown()?.[0];
const holes = (count) =>
  until(`${count} holes, not ${JSON.stringify(place())}`, () => place()?.holes.length === count);
const press = (key, code, held = {}) =>
  tell(app, {
    type: "key",
    tab: tab(),
    press: { key, code, ctrlKey: false, altKey: false, shiftKey: false, repeat: false, ...held },
  });
const pageHasFocus = () =>
  until("the focus of the page", () =>
    app.evaluate(() => document.activeElement?.hasAttribute("data-tauri-page-field")),
  );
const clickPage = async () => {
  await tell(app, { type: "focus", tab: tab() });
  await pageHasFocus();
};
const address = app.getByLabel("Search or enter URL");
const go = async (url) => {
  await address.click();
  await address.fill(url);
  await address.press("Enter");
  await until(url, () => shell.shown()?.[1].url === url);
};
const picture = async (name) => {
  if (pictures) await app.screenshot({ path: NodePath.join(pictures, `${name}.png`) });
};
/** Where an element is on the screen, as the shell counts. */
const boxOf = async (locator) => {
  const { x, y, width, height } = await locator.boundingBox();
  return [x, y, x + width, y + height].map((part) => part * 1.25);
};
const isAt = async (hole, locator) => {
  const box = await boxOf(locator);
  const cut = [hole.x, hole.y, hole.x + hole.width, hole.y + hole.height];
  for (const [index, side] of box.entries()) {
    NodeAssert.ok(Math.abs(side - cut[index]) <= 1, `${cut} is not ${box}`);
  }
};
const tabs = () => app.locator("[data-right-panel-tab-list] [data-active-tab]").count();

const checks = {
  async signsInAndSaysItsKeys() {
    await until("the keys", () => shell.keys.length > 0);
    for (const key of ["ctrl+f", "ctrl+shift+s", "ctrl+l", "ctrl+w", "f6"]) {
      NodeAssert.ok(shell.keys.includes(key), key);
    }
    // These the page does itself, and these belong to typing.
    for (const key of ["ctrl+r", "ctrl+0", "ctrl+z", "ctrl+arrowleft", "ctrl+enter", "ctrl+c"]) {
      NodeAssert.ok(!shell.keys.includes(key), key);
    }
    await until("the message box", () => app.locator("[contenteditable=true]").first().isVisible());
  },
  async opensAPageAndFocusesIt() {
    await app.keyboard.press("Alt+2");
    await go(`${strange}/one`);
    await pageHasFocus();
    NodeAssert.ok(shell.actions("focus").length > 0);
    const [left, top, right, bottom] = await boxOf(app.locator(`[data-tauri-page]`).first());
    const { area } = place();
    const drawn = [area.x, area.y, area.x + area.width, area.y + area.height];
    for (const [index, side] of [left, top, right, bottom].entries()) {
      NodeAssert.ok(Math.abs(side - drawn[index]) <= 1);
    }
  },
  async goesBackAndForward() {
    await go(`${strange}/two`);
    await app.getByLabel("Back", { exact: true }).click();
    await until("the page before", () => shell.shown()[1].url.endsWith("/one"));
    await app.getByLabel("Forward", { exact: true }).click();
    await until("the page after", () => shell.shown()[1].url.endsWith("/two"));
    await app.getByLabel("Refresh", { exact: true }).click();
    await until("a reload", () => shell.actions("reload").length === 1);
  },
  async menusGetRoundHoles() {
    const before = shell.asked.filter(({ command }) => command === "page_picture").length;
    await app.getByLabel("Preview menu").click();
    await holes(1);
    const menu = app.locator('[data-slot="menu-popup"]');
    await until("a menu that stands still", async () => {
      await isAt(place().holes[0], menu);
      return true;
    });
    const [hole] = place().holes;
    NodeAssert.ok(hole.radius > 0, "round");
    // It begins above the page, and there it stays whole.
    NodeAssert.ok(hole.y < place().area.y, "partly outside");
    await picture("menu");
    await app.getByRole("button", { name: "Zoom in" }).click();
    await until("a bigger page", () => shell.shown()[1].zoom === 1.1);
    // The short "110%" over the page.
    await holes(2);
    // A press in the page never reaches the app, and still closes the menu.
    await clickPage();
    await holes(0);
    await clickPage();
    const after = shell.asked.filter(({ command }) => command === "page_picture").length;
    NodeAssert.equal(after, before, "no picture for a menu");
  },
  async dialogsAreOnTopAtOnceAndDarkenThePage() {
    const begun = shell.asked.length;
    await clickPage();
    await press("n", "KeyN", { altKey: true });
    await until("the darkened picture", () => place().covered);
    const places = shell.asked.slice(begun).filter(({ action }) => action?.do === "place");
    const first = places.find(({ action }) => action.place.holes.length > 0);
    NodeAssert.ok(first && !first.action.place.covered, "a hole until the picture is there");
    await picture("dialog");
    await app.keyboard.type("Not an idea");
    await app.keyboard.press("Escape");
    await until("the page again", () => !place().covered);
    await pageHasFocus();
    await press("P", "KeyP", { ctrlKey: true, shiftKey: true });
    await until("the darkened picture", () => place().covered);
    NodeAssert.ok(await app.locator("[data-command-palette]").isVisible());
    await picture("palette");
    await app.keyboard.press("Escape");
    await until("the page again", () => !place().covered && place().holes.length === 0);
  },
  async hintsAndMessagesDoNotStopThePage() {
    // Where a hint opens depends on the room, so this makes one and a message over the page.
    await app.evaluate(() => {
      const portal = document.createElement("div");
      portal.id = "made-up";
      portal.innerHTML = `
        <div data-slot="tooltip-popup" style="position:fixed;left:400px;top:300px;width:90px;height:24px;background:#222;border-radius:6px"></div>
        <div data-slot="toast-portal"><div style="position:fixed;left:500px;top:600px;width:300px;height:60px;background:#222"></div></div>`;
      document.body.append(portal);
    });
    await holes(2);
    NodeAssert.ok(!place().covered);
    NodeAssert.deepEqual(
      place().holes.map(({ radius }) => radius),
      [8, 0],
    );
    await app.evaluate(() => document.getElementById("made-up").remove());
    await holes(0);
  },
  async findsOnThePage() {
    await clickPage();
    await press("f", "KeyF", { ctrlKey: true });
    await holes(1);
    // The bar is drawn a moment before it takes the keyboard, and this types faster than a person.
    await until("a bar to type in", () =>
      app.evaluate(() => document.activeElement?.matches("[role=search] input")),
    );
    await app.keyboard.type("word");
    await until("the search", () => shell.actions("find").at(-1)?.action.text === "word");
    await tell(app, { type: "found", tab: tab(), active: 2, matches: 7 });
    await until("2/7", () => app.getByText("2/7").isVisible());
    await picture("find");
    await app.keyboard.press("Enter");
    await until("the next one", () => !shell.actions("find").at(-1).action.newSession);
    await app.keyboard.press("Escape");
    await holes(0);
    await pageHasFocus();
    NodeAssert.ok(shell.actions("stopFind").length > 0);
  },
  async keysGiveTheKeyboardBack() {
    await clickPage();
    const before = shell.actions("focus").length;
    await press("b", "KeyB", { ctrlKey: true });
    await until("the page types again", () => shell.actions("focus").length > before);
    await press("b", "KeyB", { ctrlKey: true });
    await until("and once more", () => shell.actions("focus").length > before + 1);
    // This one goes to the address, and stays there.
    await press("l", "KeyL", { ctrlKey: true });
    await until("the address", () => address.evaluate((node) => node === document.activeElement));
    await app.waitForTimeout(500);
    NodeAssert.ok(await address.evaluate((node) => node === document.activeElement));
  },
  async linksAndPopupsBecomeTabs() {
    const [opener, count] = [tab(), await tabs()];
    await tell(app, { type: "link", tab: opener, url: `${strange}/link`, popup: null });
    await until("the tab of the link", () => shell.shown()?.[1].url.endsWith("/link"));
    NodeAssert.equal(await tabs(), count + 1);
    const page = { url: "about:blank", at: 0, visited: ["about:blank"], zoom: 1, muted: false };
    shell.pages.set("popup-1", page);
    const opened = shell.actions("open").length;
    await tell(app, { type: "link", tab: tab(), url: "about:blank", popup: 1 });
    await until("the tab of the popup", () => shell.shown()?.[1] === page);
    NodeAssert.equal(shell.actions("open").length, opened, "it is not loaded again");
    NodeAssert.equal(await tabs(), count + 2);
    await tell(app, { type: "closed", tab: tab() });
    await until("no popup", async () => (await tabs()) === count + 1);
    NodeAssert.ok(![...shell.pages.values()].includes(page));
  },
  async aLostPageComesBack() {
    const [lost] = shell.shown();
    const url = shell.shown()[1].url;
    const failed = { kind: "LoadFailed", url, title: "", code: -1000, description: "Stopped" };
    const state = { navStatus: failed, canGoBack: false, canGoForward: false, zoomFactor: 1 };
    await tell(app, {
      type: "state",
      tab: lost,
      state: { ...state, audioMuted: false, audible: false },
    });
    // The real shell has closed it by then.
    shell.pages.delete(lost);
    await until("the reason", () =>
      app.getByText("-1000").or(app.getByText("Stopped")).first().isVisible(),
    );
    await app.getByLabel("Refresh", { exact: true }).click();
    await until("the page again", () => shell.shown()?.[1].url === url);
  },
  async hidesAndShowsThePanel() {
    const [key] = shell.shown();
    await clickPage();
    await press("2", "Digit2", { altKey: true });
    await until("no page", () => !shell.shown());
    NodeAssert.ok(shell.pages.has(key), "it goes on");
    await app.keyboard.press("Alt+2");
    await until("the page", () => shell.shown()?.[0] === key);
    await pageHasFocus();
  },
  async pagesStayWithTheirThread() {
    // A message makes the draft a thread, answered by a stand-in for the agent.
    const [key] = shell.shown();
    await app.locator("[contenteditable=true]").first().click();
    await app.keyboard.type("Hello");
    await app.keyboard.press("Enter");
    await until("a thread", () => !app.url().includes("/draft/"));
    await until("its page", () => shell.shown()?.[0] === key);
    const thread = app.url();
    await app.keyboard.press("Control+Shift+O");
    await until("another thread", () => app.url() !== thread);
    await until("no page", () => !shell.shown());
    NodeAssert.ok(shell.pages.has(key), "it goes on");
    await app.goBack();
    await until("the page", () => shell.shown()?.[0] === key);
  },
  async tabsComeBackAfterALoadOfTheApp() {
    const url = shell.shown()[1].url;
    await app.reload();
    await until("an app without pages", () => shell.pages.size === 0);
    await until("the same page", () => shell.shown()?.[1].url === url);
  },
  async aThreadGetsAWindowOfItsOwn() {
    const thread = app.locator("[data-thread-item]").first();
    const open = async () => {
      await thread.click({ button: "right" });
      const [child] = await Promise.all([
        app.waitForEvent("popup"),
        app.getByRole("menuitem", { name: /window/i }).click(),
      ]);
      const [{ name, action }] = shell.asked
        .filter(({ command }) => command === "thread_window")
        .slice(-1);
      NodeAssert.equal(action, "allow");
      shell.threads.set(name, child);
      await until("the chat", () => child.getByText("Hello").first().isVisible());
      return { name, child };
    };
    const first = await open();
    if (pictures) await first.child.screenshot({ path: NodePath.join(pictures, "thread.png") });
    await app.getByRole("button", { name: "Show window" }).click();
    await until("a shown window", () =>
      shell.asked.some(({ name, action }) => action === "reveal" && name === first.name),
    );
    // The app closes it, and the shell does what a page cannot do itself there.
    await app.getByRole("button", { name: "Bring back here" }).first().click();
    await until("a closed window", () => first.child.isClosed());
    // The person closes it.
    const second = await open();
    await tell(app, { type: "windowClosed", name: second.name });
    await until("the thread here again", () => app.getByText("Hello").first().isVisible());
  },
  async devicePreviewsKeepTheirWidth() {
    const setting = { _tag: "freeform", width: 2560, height: 800 };
    await app.evaluate((viewport) => {
      const key = "t3code:client-settings:v1";
      const settings = JSON.parse(localStorage.getItem(key) ?? "{}");
      localStorage.setItem(key, JSON.stringify({ ...settings, browserDefaultViewport: viewport }));
    }, setting);
    await app.reload();
    await until("an app without pages", () => shell.pages.size === 0);
    await until("the page", () => shell.shown());
    const [opener] = shell.shown();
    await tell(app, { type: "link", tab: opener, url: `${strange}/wide`, popup: null });
    await until("the wide page", () => shell.shown()?.[1].url.endsWith("/wide"));
    await until("its place", () => place()?.scale < 1);
    const { area, page, scale } = place();
    NodeAssert.equal(Math.round(page.width / scale), setting.width);
    NodeAssert.deepEqual(area, page);
    await picture("wide");
  },
  async everyTabUsesTheProfileItNames() {
    await app.evaluate(() => {
      const key = "t3code:client-settings:v1";
      const settings = JSON.parse(localStorage.getItem(key));
      const work = { id: "profile-work", name: "Work", kind: "persistent" };
      const changed = { browserProfiles: [work], browserDefaultProfileId: work.id };
      localStorage.setItem(key, JSON.stringify({ ...settings, ...changed }));
    });
    await app.reload();
    await until("an app without pages", () => shell.pages.size === 0);
    await until("the page", () => shell.shown());
    // The second one starts with everything that the first one had to load.
    for (const name of ["first", "second"]) {
      const before = await tabs();
      await app.getByLabel("Add panel surface").click();
      await app
        .getByRole("menuitem", { name: /browser/i })
        .first()
        .click();
      await until("a tab", async () => (await tabs()) > before);
      await go(`${strange}/${name}`);
      NodeAssert.equal(shell.shown()[1].profile, "profile-work");
    }
  },
  async filesOfAPageAreAnnounced() {
    await tell(app, { type: "downloaded", tab: tab(), file: "report.pdf", saved: true });
    await tell(app, { type: "downloaded", tab: tab(), file: "big.iso", saved: false });
    await until(
      "both",
      async () =>
        (await app.getByText("Downloaded report.pdf").count()) &&
        (await app.getByText("Could not download big.iso").count()),
    );
    const [key] = shell.shown();
    const download = { id: "1", fileName: "x.zip" };
    const failed = { url: `${strange}/x.zip`, title: "", code: -3, description: "ERR_ABORTED" };
    const state = { canGoBack: false, canGoForward: false, audioMuted: false, audible: false };
    await tell(app, {
      type: "state",
      tab: key,
      state: { ...state, zoomFactor: 1, navStatus: { kind: "LoadFailed", ...failed, download } },
    });
    await until("the name of the file", () => app.getByText("was downloaded instead").count());
    NodeAssert.equal(await app.getByRole("link", { name: "Download" }).count(), 0);
  },
  async clearsTheProfileThatIsOpen() {
    await app.getByLabel("Preview menu").click();
    await app.getByRole("menuitem", { name: "Clear cookies" }).click();
    await until("the request", () =>
      shell.asked.some(
        ({ command, profile, incognito, what }) =>
          command === "clear_profile" &&
          profile === "profile-work" &&
          !incognito &&
          what === "cookies",
      ),
    );
  },
  async picturesAndPagesGoWithTheirTab() {
    await app.evaluate(() => {
      window.pictures = new Set();
      const { createObjectURL, revokeObjectURL } = URL;
      URL.createObjectURL = (blob) => {
        const url = createObjectURL.call(URL, blob);
        if (blob.type === "image/png") window.pictures.add(url);
        return url;
      };
      URL.revokeObjectURL = (url) => {
        window.pictures.delete(url);
        revokeObjectURL.call(URL, url);
      };
    });
    // One closes while its picture shows, the other while the picture is on its way.
    for (const wait of [400, 0]) {
      await go(`${strange}/picture`);
      const key = tab();
      const before = shell.asked.filter(({ command }) => command === "page_picture").length;
      await app.keyboard.press("Control+Shift+P");
      await until(
        "a request for a picture",
        () => shell.asked.filter(({ command }) => command === "page_picture").length > before,
      );
      if (wait) await until("a picture", () => app.evaluate(() => window.pictures.size === 1));
      await tell(app, { type: "closed", tab: key });
      await until("no page", () => !shell.pages.has(key));
      // The tab beside it shows now, and has a picture of its own until the dialog closes.
      await new Promise((resolve) => setTimeout(resolve, 300));
      await app.keyboard.press("Escape");
      await until("no picture", () => app.evaluate(() => window.pictures.size === 0));
    }
  },
  async aDeletedThreadTakesItsPagesFromEveryWindow() {
    await go(`${strange}/last`);
    const key = tab();
    const thread = app.url();
    const other = await shell.context.newPage();
    await other.goto(thread);
    const asked = (kind) =>
      shell.asked.some(
        (entry) => entry.app === other && entry.tab === key && entry.action?.do === kind,
      );
    await until("the page in both windows", () => asked("open"));
    // Chromium draws only the window in front.
    await app.bringToFront();
    await app.locator("[data-thread-item]").first().click({ button: "right" });
    await app.getByRole("menuitem", { name: /^Delete/ }).click();
    await until("a picture behind the question", () =>
      // Other tabs of the thread have an element too, which can come first.
      app.evaluate(() => document.querySelector("[data-tauri-page] img:not([hidden])") !== null),
    );
    await picture("question");
    await app.getByRole("button", { name: "Confirm" }).click();
    await until("no page in the other window", () => asked("close"));
    await until("no picture", () => app.evaluate(() => window.pictures.size === 0));
    await other.close();
  },
  async anotherWindowHasItsOwnPages() {
    const other = await shell.context.newPage();
    const start = shell.asked.length;
    await other.goto(server.origin);
    await until("another window", () =>
      shell.asked
        .slice(start)
        .some(({ app, command }) => app === other && command === "pages_ready"),
    );
    await other.close();
  },
  async strangersGetNothing() {
    // The panel has a profile of its own, so no cookie of the app. This is worse: it has that too.
    const panel = await shell.browser.newContext();
    const page = await panel.newPage();
    await page.goto(`${strange}/`);
    const reached = await page.evaluate(async (origin) => {
      const found = [];
      for (const name of ["__TAURI_INTERNALS__", "__TAURI__", "ipc", "slopPages"]) {
        if (name in window) found.push(name);
      }
      const ways = ["", "api/auth/session", "api/orchestration/threads/a/history", "mcp"];
      for (const way of ways) {
        for (const credentials of ["include", "omit"]) {
          try {
            await (await fetch(`${origin}/${way}`, { credentials })).text();
            found.push(`read ${way}`);
          } catch {}
        }
      }
      for (const way of [
        "ipc://localhost/page",
        "http://ipc.localhost/page",
        "file:///etc/passwd",
      ]) {
        try {
          await fetch(way);
          found.push(way);
        } catch {}
      }
      const socket = new WebSocket(`${origin.replace("http", "ws")}/ws`);
      const opened = await new Promise((resolve) => {
        socket.onopen = () => resolve(true);
        socket.onerror = () => resolve(false);
      });
      if (opened) found.push("socket");
      return found;
    }, server.origin);
    NodeAssert.deepEqual(reached, []);
    // Also when it opens the app itself, it is a stranger there.
    await page.goto(server.origin);
    const session = await page.evaluate(() =>
      fetch("/api/auth/session").then((answer) => answer.json()),
    );
    NodeAssert.equal(session.authenticated, false);
    await panel.close();
    // A page of another site in the browser that is signed in.
    const signedIn = await shell.context.newPage();
    await signedIn.goto(`${strange}/`);
    const opened = await signedIn.evaluate(
      (address) =>
        new Promise((resolve) => {
          const socket = new WebSocket(address);
          socket.onopen = () => resolve(true);
          socket.onerror = () => resolve(false);
        }),
      `${server.origin.replace("http", "ws")}/ws`,
    );
    NodeAssert.equal(opened, false, "a socket of another site");
    await signedIn.close();
  },
  async stopsWithItsInput() {
    server.stop();
    const late = new Promise((resolve) => setTimeout(resolve, 8_000, "late"));
    NodeAssert.equal(await Promise.race([server.ended, late]), 0);
  },
};

let failed = 0;
for (const [name, check] of Object.entries(checks)) {
  try {
    await check();
    console.log(`ok      ${name}`);
  } catch (error) {
    failed += 1;
    await picture(`failed-${name}`).catch(() => {});
    console.log(
      `FAILED  ${name}\n        ${error.message}\n        ${error.stack.split("\n").find((line) => line.includes("check.mjs"))}`,
    );
  }
}
if (wrong.length > 0) console.log(`Errors in the app: ${wrong.join("\n")}`);
website.close();
await shell.browser.close();
server.clean();
process.exit(failed || wrong.length ? 1 : 0);
