// Keeps both servers and browsers open and runs small scripts in them, to look for differences by
// hand. Put `name.mjs` in the folder `jobs` of the compare folder: its default export gets one side
// (`it`) and the stage, and runs on both sides at the same time. The output lands in `name.out`.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { newContext, openStage, root, sleep, watch } from "./stage.mjs";
import { signIn } from "./steps.mjs";

const stage = await openStage({ fresh: process.argv.includes("--fresh") });
const jobs = NodePath.join(root, "jobs");
NodeFS.rmSync(jobs, { recursive: true, force: true });
NodeFS.mkdirSync(jobs);
await Promise.all(Object.values(stage.sides).map((it) => signIn(it)));
console.log("ready");
let running = true;
process.on("SIGTERM", () => (running = false));
let count = 0;
/** Problems that are named once in DIFFERENCES.md, and what the browser adds to each refused request. */
const short = (problem) =>
  /Failed to load resource|POST .*\/api\/activity|\/bounded\?/.test(problem)
    ? ""
    : problem.replaceAll(/[0-9a-f-]{36}/g, "ID");
async function run(name) {
  const file = NodePath.join(jobs, name);
  const work = NodePath.join(jobs, `${name}.${++count}.run`);
  NodeFS.renameSync(file, work);
  const out = [];
  // Read again each time, so a change in it needs no new start.
  const { answersReport, report, tools } = await import(`./steps.mjs?${count}`);
  // Each script has pages of its own, so several can run at the same time.
  const here = { browser: stage.browser, sides: {} };
  try {
    const code = NodeFS.readFileSync(work, "utf8");
    const url = `data:text/javascript;base64,${Buffer.from(`${code}\n// ${count}`).toString("base64")}`;
    const script = (await import(url)).default;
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
        try {
          await page.goto("/");
          await page
            .getByRole("banner", { name: "Projects in this window" })
            .waitFor({ timeout: 45_000 });
          await tools(it).openProject(code.includes("// laptop") ? "My laptop" : "demo-shop");
          await script({ it, log, stage, page, ...tools(it) });
        } catch (error) {
          log(`FAILED ${error.message.split("\n").slice(0, 5).join(" ").slice(0, 500)}`);
          await page.screenshot({ path: NodePath.join(root, `failed-${name}-${side}.png`) });
        }
        await context.close();
        for (const problem of new Set(it.problems.map(short)))
          if (problem) log(`problem: ${problem.slice(0, 400)}`);
        out.push(`===== ${it.name}`, ...lines);
      }),
    );
    out.push("===== differences", ...(await report(here)));
    if (code.includes("// answers")) out.push("===== answers", ...answersReport(here));
  } catch (error) {
    out.push(String(error.stack));
  }
  await here.paper?.close();
  NodeFS.writeFileSync(`${file}.tmp`, `${out.join("\n")}\n`);
  NodeFS.renameSync(`${file}.tmp`, file.replace(/\.mjs$/, ".out"));
}
while (running) {
  for (const name of NodeFS.readdirSync(jobs).filter((name) => name.endsWith(".mjs")))
    void run(name);
  await sleep(100);
}
await stage.close();
