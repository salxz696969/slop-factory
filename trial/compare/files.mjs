// Looks for files by name on both servers, in one project with the names of this repository, and
// compares the first ten answers.
//   trial/compare/sandbox.sh node trial/compare/files.mjs [query...]
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { connect } from "../../rust/standins/client.mjs";
import { cookieOf, folders, root, SIDES, sleep, startServer, stop } from "./stage.mjs";

const repo = NodePath.join(import.meta.dirname, "../..");
const usual =
  "ChatComposer chatcomposer composr chatcompser search.rs mod.rs index.ts settings setings panel usage/mod core/fork.rs src/components/ui/button.tsx button threda sidebar tsx git action use thread *.css web *.mjs xyzzyq a";
const queries = process.argv.length > 2 ? process.argv.slice(2) : usual.split(" ");
queries.push("chat view", "web composer menu");
const project = NodePath.join(root, "names");
const git = (cwd, ...args) =>
  NodeChildProcess.execFileSync("git", ["-c", "safe.directory=*", ...args], {
    cwd,
    encoding: "utf8",
    maxBuffer: 1e9,
  });
NodeFS.rmSync(project, { recursive: true, force: true });
const names = git(
  repo,
  "ls-files",
  "apps/web/src",
  "packages/shared",
  "packages/contracts",
  "rust",
);
for (const name of names.trim().split("\n")) {
  const file = NodePath.join(project, name);
  NodeFS.mkdirSync(NodePath.dirname(file), { recursive: true });
  NodeFS.writeFileSync(file, "");
  NodeFS.utimesSync(file, 1_700_000_000, 1_700_000_000);
}
git(project, "init", "-qb", "main");
git(project, "add", ".");
git(project, "-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-qm", "one");

async function play(side) {
  const { data } = folders(side);
  NodeFS.rmSync(NodePath.join(root, side), { recursive: true, force: true });
  NodeFS.mkdirSync(data, { recursive: true });
  const server = await startServer(side);
  try {
    const window = await connect(SIDES[side].server, await cookieOf(side, server.code));
    await window.call("projects.mutate", {
      type: "project.create",
      commandId: NodeCrypto.randomUUID(),
      projectId: NodeCrypto.randomUUID(),
      title: "names",
      workspaceRoot: project,
      createdAt: new Date().toISOString(),
    });
    const out = {};
    const ask = (query, kind) =>
      window.call("projects.searchEntries", { cwd: project, query, limit: 10, kind });
    await ask("a");
    await sleep(1000);
    for (const query of queries)
      for (const kind of [undefined, "file"]) {
        const { entries, truncated } = await ask(query, kind);
        out[`${query}${kind ? " (files)" : ""}`] = {
          paths: entries.map(({ path }) => path),
          truncated,
        };
      }
    return out;
  } finally {
    await stop(server);
  }
}

const [ts, rs] = await Promise.all(["ts", "rs"].map(play));
let same = 0;
for (const [query, expected] of Object.entries(ts)) {
  const got = rs[query];
  const missing = expected.paths.filter((path) => !got.paths.includes(path));
  if (!missing.length && expected.paths[0] === got.paths[0]) same++;
  console.log(
    `${query}: ${missing.length} of ${expected.paths.length} differ, first ${expected.paths[0] === got.paths[0] ? "the same" : "DIFFERENT"}, more ${expected.truncated} | ${got.truncated}`,
  );
  // Files with equal points come in any order.
  if (missing.length || expected.paths[0] !== got.paths[0])
    for (const [index, path] of expected.paths.entries())
      console.log(`    ${path.padEnd(70)} | ${got.paths[index]}`);
}
console.log(`${same} of ${Object.keys(ts).length} the same`);
