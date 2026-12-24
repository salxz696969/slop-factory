// Runs one script with steps on both sides at the same time, each in a browser profile of its own.
import * as NodePath from "node:path";
import { newContext, root, sleep, startServer, stop, watch } from "./stage.mjs";

/** Problems that DIFFERENCES.md names once, and what the browser adds to each refused request. */
const quiet = (problem) =>
  /Failed to load resource|flushSync was called|\/bounded\?/.test(problem)
    ? ""
    : problem.replaceAll(/[0-9a-f-]{36}/g, "ID").replaceAll(/127\.0\.0\.1:\d+/g, "HOST");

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
      const context = await newContext(stage.browser, side, await main.context.cookies());
      const page = await context.newPage();
      const it = { ...main, context, page, problems: [], frames: [], looks: [] };
      here.sides[side] = it;
      watch(it, page);
      const restart = async (signal = "SIGTERM", pause = 0) => {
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
        await page.goto("/");
        await page
          .getByRole("banner", { name: "Projects in this window" })
          .waitFor({ timeout: 45_000 });
        await tools(it).openProject(project);
        await steps({ it, log, stage, page, restart, ...tools(it) });
      } catch (error) {
        log(`FAILED ${error.message.split("\n").slice(0, 5).join(" ").slice(0, 500)}`);
        await page
          .screenshot({ path: NodePath.join(root, `failed-${name}-${side}.png`) })
          .catch(() => undefined);
      }
      await context.close();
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
