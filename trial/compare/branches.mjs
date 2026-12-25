// Starts threads in new worktrees on both servers and compares the names of their branches, what
// the thread says when there is none, and what the model is asked.
//   trial/compare/sandbox.sh node trial/compare/branches.mjs
import * as NodeAssert from "node:assert/strict";
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import { connect } from "../../rust/standins/client.mjs";
import { cookieOf, folders, root, SIDES, sleep, startServer, stop } from "./stage.mjs";

const standins = NodePath.join(import.meta.dirname, "../../rust/standins");
const custom = { branchNamingMode: "custom", branchNameInstructions: "Start with ABC-" };
/** Settings to change first, the message, and a branch that was chosen. */
const steps = [
  [{}, "Add a “Größe” filter, please"],
  [{}, "Add a “Größe” filter, please"],
  [{}, "notitle here"],
  [{}, "on my own branch", "mine/own"],
  [{}, "on a branch of the app", "t3/0a1b2c3d"],
  [{ branchNamePrefix: "my team//x" }, "with a prefix"],
  [{ branchNamingMode: "semantic" }, "with a meaning"],
  [custom, "with instructions"],
  [{ branchNamingMode: "static", branchNamePrefix: "" }, "deep/er thoughts"],
];

async function play(side) {
  const { data } = folders(side);
  const project = NodePath.join(root, side, "project");
  const asked = NodePath.join(root, side, "asked.ndjson");
  NodeFS.rmSync(NodePath.join(root, side), { recursive: true, force: true });
  for (const folder of [data, project]) NodeFS.mkdirSync(folder, { recursive: true });
  const git = (...args) => NodeChildProcess.execFileSync("git", args, { cwd: project });
  git("init", "-qb", "main");
  git("-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-qm", "one", "--allow-empty");
  const config = { binaryPath: NodePath.join(standins, "codex.mjs") };
  const environment = [{ name: "STANDIN_LOG", value: asked, sensitive: false }];
  const codex = { driver: "codex", enabled: true, environment, config };
  NodeFS.writeFileSync(
    NodePath.join(data, "settings.json"),
    JSON.stringify({ providerInstances: { codex } }),
  );
  const server = await startServer(side);
  const out = [];
  try {
    const window = await connect(SIDES[side].server, await cookieOf(side, server.code));
    const projectId = NodeCrypto.randomUUID();
    await window.call("projects.mutate", {
      type: "project.create",
      commandId: NodeCrypto.randomUUID(),
      projectId,
      title: "project",
      workspaceRoot: project,
      createdAt: new Date().toISOString(),
    });
    const db = new NodeSqlite.DatabaseSync(
      NodePath.join(
        data,
        NodeFS.readdirSync(data).find((name) => name === "statev2.sqlite"),
      ),
      { readOnly: true },
    );
    const rows = (table, thread) =>
      db
        .prepare(
          `SELECT payload_json AS row FROM orchestration_v2_projection_${table} WHERE thread_id = ?`,
        )
        .all(thread)
        .map(({ row }) => JSON.parse(row));
    for (const [patch, text, branch] of steps) {
      if (Object.keys(patch).length) await window.call("server.updateSettings", { patch });
      const threadId = NodeCrypto.randomUUID();
      await window.call("orchestration.launchThread", {
        commandId: NodeCrypto.randomUUID(),
        threadId,
        projectId,
        title: "a thread",
        generateTitle: false,
        modelSelection: { instanceId: "codex", model: "gpt-6-luna" },
        runtimeMode: "full-access",
        interactionMode: "default",
        workspaceStrategy: { type: "worktree", baseRef: "main", ...(branch && { branch }) },
        initialMessage: { messageId: NodeCrypto.randomUUID(), text, attachments: [] },
      });
      for (const end = Date.now() + 15000; Date.now() < end; await sleep(50))
        if (rows("runs", threadId)[0]?.status === "completed") break;
      const [thread] = rows("threads", threadId);
      const head = NodeChildProcess.execFileSync("git", ["branch", "--show-current"], {
        cwd: thread.worktreePath,
      });
      // The first name is random.
      const plain = (words) => words?.replaceAll(/[0-9a-f]{8}(?=\.| |$)/g, "a name");
      out.push({
        text,
        branch: plain(thread.branch),
        head: plain(head.toString().trim()),
        run: rows("runs", threadId)[0]?.status,
        notices: rows("turn_items", threadId)
          .filter(({ type }) => type === "system_notice")
          .map(({ title, message }) => ({ title, message: plain(message) })),
      });
    }
  } finally {
    await stop(server);
  }
  const prompts = NodeFS.readFileSync(asked, "utf8").trim().split("\n").map(JSON.parse);
  out.push(...prompts.filter(({ kind }) => kind === "text").map(({ value }) => value));
  return out;
}

const [ts, rs] = await Promise.all(["ts", "rs"].map(play));
let wrong = 0;
for (const [index, expected] of ts.entries())
  try {
    NodeAssert.deepEqual(rs[index], expected);
  } catch (error) {
    wrong++;
    console.log(`DIFFERENT: ${error.message}`);
  }
if (rs.length !== ts.length) wrong++;
for (const step of ts) console.log(typeof step === "string" ? step : JSON.stringify(step));
console.log(wrong ? `${wrong} different` : "all the same");
process.exit(wrong ? 1 : 0);
