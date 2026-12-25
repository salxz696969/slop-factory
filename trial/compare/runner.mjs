// Runs one script with steps on both sides at the same time, each in a browser profile of its own.
import * as NodePath from "node:path";
import { newContext, root, sleep, startServer, stop, watch } from "./stage.mjs";

/** Problems that DIFFERENCES.md names once, and what the browser adds to each refused request. */
const quiet = (problem) =>
  /Failed to load resource|flushSync was called|\/bounded\?/.test(problem)
    ? ""
    : problem.replaceAll(/[0-9a-f-]{36}/g, "ID").replaceAll(/127\.0\.0\.1:\d+/g, "HOST");

/** The page of the open Electron window, also after the program was started again. */
const currentPage = (main) =>
  new Proxy(
    {},
    {
      get(_, key) {
        const value = main.page[key];
        return typeof value === "function" ? value.bind(main.page) : value;
      },
    },
  );
/** Closes other windows and forgets drafts and layout, as a new browser profile does. */
async function emptyProfile(main) {
  for (const window of main.app.windows())
    if (window !== main.page && window.url().startsWith(main.start)) await window.close();
  await main.page.setViewportSize({ width: 1440, height: 900 });
  await main.page.evaluate(() => sessionStorage.clear());
  // From outside, because the page writes its layout once more when it goes away.
  await main.page.goto("about:blank");
  await main.app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows()[0].webContents.session.clearStorageData({
      storages: ["localstorage", "indexdb"],
    }),
  );
}

export async function runSteps(
  stage,
  steps,
  name,
  { project = "demo-shop", answers = false } = {},
) {
  // Read again each time, so a change needs no new start.
  const { answersReport, report, tools } = await import(`./steps.mjs?${Date.now()}`);
  const here = { browser: stage.browser, sides: {} };
  const out = [];
  await Promise.all(
    Object.entries(stage.sides).map(async ([side, main]) => {
      const lines = [];
      const log = (...values) =>
        lines.push(
          values
            .map((value) => (typeof value === "string" ? value : JSON.stringify(value)))
            .join(" "),
        );
      // Drafts are kept per profile, so scripts that share one would write in each other's.
      // Electron has one profile and one window, so its steps run one after another in that window.
      const electron = side === "el";
      const context = electron
        ? main.context
        : await newContext(stage.browser, side, await main.context.cookies());
      const page = electron ? currentPage(main) : await context.newPage();
      const it = { ...main, context, page, problems: [], frames: [], looks: [] };
      here.sides[side] = it;
      if (electron) Object.assign(main, { problems: it.problems, frames: it.frames });
      else watch(it, page);
      const openWindow = async () => {
        if (!electron) return context.newPage();
        const opened = main.app.waitForEvent("window");
        await page.keyboard.press("Control+Shift+N");
        const window = await opened;
        await window.locator("[contenteditable=true], main").first().waitFor({ timeout: 45_000 });
        return window;
      };
      const restart = async (signal = "SIGTERM", pause = 0) => {
        if (electron) {
          const before = page.url();
          await main.restart(signal);
          await sleep(pause);
          it.running = main.running;
          await page.goto(before);
          await page.locator("[contenteditable=true]").first().waitFor({ timeout: 45_000 });
          return;
        }
        await stop(main.server, signal);
        await sleep(pause);
        main.server = await startServer(side, true);
        // The app waits longer after each failed try, so ask it to try now.
        const now = page.getByRole("button", { name: /^Retry/ });
        for (const end = Date.now() + 20_000; Date.now() < end; await sleep(300)) {
          if (await now.count())
            await now
              .first()
              .click({ timeout: 1000 })
              .catch(() => undefined);
          else if (!(await page.getByText(/is reconnecting/).count())) break;
        }
      };
      try {
        if (electron) await emptyProfile(main);
        await page.goto(electron ? main.start : "/");
        await page
          .getByRole("banner", { name: "Projects in this window" })
          .waitFor({ timeout: 45_000 });
        await tools(it).openProject(project);
        await steps({ it, log, stage, page, restart, openWindow, ...tools(it) });
      } catch (error) {
        log(`FAILED ${error.message.split("\n").slice(0, 5).join(" ").slice(0, 500)}`);
        await page
          .screenshot({ path: NodePath.join(root, `failed-${name}-${side}.png`) })
          .catch(() => undefined);
      }
      if (!electron) {
        // A closed page still sends its last lines for the activity log. A closed profile does not.
        await page.close();
        await sleep(500);
        await context.close();
      }
      for (const problem of new Set(it.problems.map(quiet)))
        if (problem) log(`problem: ${problem.slice(0, 400)}`);
      if (lines.length) out.push(`${it.name}:`, ...lines);
    }),
  );
  out.push(...(await report(here)));
  if (answers) out.push("answers:", ...answersReport(here));
  await here.paper?.close();
  return out;
}
