// Does the steps of every file in `steps/` on both servers and prints each difference, also in
// `report.md` of the compare folder, next to `shots/` with the pictures.
//   node trial/compare/run.mjs [--fresh] [part of a file name...]
// COMPARE_WITH=electron ELECTRON_APP=<built cloud/electron-app> puts Electron in the place of Rust.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeURL from "node:url";
import { runSteps } from "./runner.mjs";
import { openStage, root, second } from "./stage.mjs";
import { signIn } from "./steps.mjs";

const words = process.argv.slice(2).filter((word) => !word.startsWith("--"));
const folder = NodePath.join(import.meta.dirname, "steps");
const files = NodeFS.readdirSync(folder)
  .filter(
    (file) => file.endsWith(".mjs") && (!words.length || words.some((word) => file.includes(word))),
  )
  .toSorted();
const stage = await openStage({ fresh: process.argv.includes("--fresh") });
const parts = new Map();
let broken = false;
try {
  // Electron signs itself in.
  await Promise.all(Object.values(stage.sides).map((it) => it.side !== "el" && signIn(it)));
  const scripts = await Promise.all(
    files.map(async (file) => [
      file,
      await import(NodeURL.pathToFileURL(NodePath.join(folder, file)).href),
    ]),
  );
  const work = async (list) => {
    for (let next; (next = list.shift());) {
      const [file, script] = next;
      const begun = Date.now();
      const out = await runSteps(stage, script.default, file, script.options);
      broken ||= out.some((line) => line.startsWith("FAILED"));
      parts.set(file, out);
      console.log(
        `\n######## ${file} (${Math.round((Date.now() - begun) / 1000)} s)\n${out.join("\n")}`,
      );
    }
  };
  // Steps that only ask the servers would compare the same server twice.
  const useful = scripts.filter(([, script]) => second !== "el" || !script.options?.servers);
  const together = useful.filter(([, script]) => !script.options?.alone);
  const workers = second === "el" ? 1 : Number(process.env.COMPARE_WORKERS || 3);
  await Promise.all(Array.from({ length: workers }, () => work(together)));
  await work(useful.filter(([, script]) => script.options?.alone));
} finally {
  await stage.close();
}
NodeFS.writeFileSync(
  NodePath.join(root, "report.md"),
  files
    .map((file) => `# ${file}\n\n${(parts.get(file) ?? ["did not run"]).join("\n")}\n`)
    .join("\n"),
);
console.log(`\nReport: ${NodePath.join(root, "report.md")}`);
// Something in the browser can keep this program open for ever.
process.exit(broken ? 1 : 0);
