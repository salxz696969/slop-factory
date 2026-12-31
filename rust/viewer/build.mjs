// Makes `built/`, which the server has in it: the page of `source/` with its libraries, and Monaco as it comes.
// Run `npm install && npm run build` here after a change. `MODULES` names another folder with the packages.
import { build } from "esbuild";
import { cpSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const here = import.meta.dirname, modules = process.env.MODULES ?? join(here, "node_modules"), monaco = process.env.MONACO ?? join(modules, "monaco-editor");
const out = join(here, "built");
rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "vs"), { recursive: true });
await build({
  entryPoints: [join(here, "source/page.ts")], bundle: true, splitting: true, format: "esm", minify: true, target: ["safari15.4", "chrome110"],
  outdir: out, chunkNames: "part-[hash]", nodePaths: [modules], legalComments: "none", logLevel: "warning",
  // Pictures of these libraries and other systems are of no use here.
  external: ["fs", "path", "crypto", "stream", "util"],
});
for (const file of ["index.html", "page.css", "worker.js"]) cpSync(join(here, "source", file), join(out, file));
// Without its translations, and with the readers of languages that have one.
for (const part of ["base", "editor", "basic-languages", "language", "loader.js"]) cpSync(join(monaco, "min/vs", part), join(out, "vs", part), { recursive: true });
const notices = ["monaco-editor", "three", "mammoth", "xlsx", "jszip", "mermaid", "katex"].map((name) => {
  const folder = name === "monaco-editor" ? monaco : join(modules, name), about = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
  const file = readdirSync(folder).find((it) => /^licen[cs]e/i.test(it));
  return `${name} ${about.version} (${about.license})\n\n${file ? readFileSync(join(folder, file), "utf8").trim() : ""}\n`;
});
writeFileSync(join(out, "LICENSES.txt"), notices.join(`\n${"-".repeat(80)}\n\n`));
