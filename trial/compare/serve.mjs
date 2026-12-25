// Keeps both servers and browsers open and runs small scripts in them, to look for differences by
// hand. Put `name.mjs` in the folder `jobs` of the compare folder, written like the files in
// `steps/`. The output lands in `name.out`.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { runSteps } from "./runner.mjs";
import { openStage, root, sleep } from "./stage.mjs";
import { signIn } from "./steps.mjs";

const stage = await openStage({ fresh: process.argv.includes("--fresh") });
const jobs = NodePath.join(root, "jobs");
NodeFS.rmSync(jobs, { recursive: true, force: true });
NodeFS.mkdirSync(jobs);
await Promise.all(Object.values(stage.sides).map((it) => it.side !== "el" && signIn(it)));
console.log("ready");
let running = true;
process.on("SIGTERM", () => (running = false));
let count = 0;
async function run(name) {
  const file = NodePath.join(jobs, name);
  const work = NodePath.join(jobs, `${name}.${++count}.run`);
  NodeFS.renameSync(file, work);
  let out;
  try {
    const code = Buffer.from(`${NodeFS.readFileSync(work, "utf8")}\n// ${count}`);
    const script = await import(`data:text/javascript;base64,${code.toString("base64")}`);
    out = await runSteps(stage, script.default, name, script.options);
  } catch (error) {
    out = [String(error.stack)];
  }
  NodeFS.writeFileSync(`${file}.tmp`, `${out.join("\n")}\n`);
  NodeFS.renameSync(`${file}.tmp`, file.replace(/\.mjs$/, ".out"));
}
while (running) {
  for (const name of NodeFS.readdirSync(jobs).filter((name) => name.endsWith(".mjs")))
    void run(name);
  await sleep(100);
}
await stage.close();
