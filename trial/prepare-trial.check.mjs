#!/usr/bin/env node
// Shows that nothing goes on by itself in a copy that prepare-trial.mjs made, with made-up threads
// and stand-ins for the agents. Start it through the clean room, about two minutes:
//   rust-ui/tools/clean-room.sh /tmp/room node trial/prepare-trial.check.mjs [seconds to wait, 60]
import * as NodeAssert from "node:assert/strict";
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import { connect } from "../rust/standins/client.mjs";
import { prepare } from "./prepare-trial.mjs";

const here = import.meta.dirname;
const server = NodePath.join(here, "../rust/target/debug/slop-factory-server");
const seconds = Number(process.argv[2] ?? 60);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const uuid = () => NodeCrypto.randomUUID();
const work = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-trial-"));
const at = (...names) => NodePath.join(work, ...names);
const tool = NodePath.join(here, "prepare-trial.mjs");
const MARK = "made-up-secret-7f3a";

async function until(what, test, limit = 30_000) {
  for (const end = Date.now() + limit; Date.now() < end; await sleep(50)) {
    const found = await test();
    if (found) return found;
  }
  throw new Error(`waited too long for ${what}`);
}

const running = new Set();
/** Starts the server on a folder, with agents that write down each start and each message. */
async function start(data, port, log) {
  const child = NodeChildProcess.spawn(server, ["--data-dir", data, "--port", String(port)], {
    env: { ...process.env, STANDIN_LOG: log, STANDIN_MEMORY: "1" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  running.add(child);
  let said = "";
  for (const stream of [child.stdout, child.stderr]) stream.on("data", (part) => (said += part));
  const ended = new Promise((resolve) => child.once("exit", resolve));
  const credential = await until(`a server on ${data}: ${said}`, () => {
    if (child.exitCode !== null) throw new Error(said);
    return /token=([A-Za-z0-9]{8,})/.exec(said)?.[1];
  });
  const origin = `http://127.0.0.1:${port}`;
  const answer = await until("the sign-in", () =>
    fetch(`${origin}/api/auth/browser-session`, {
      method: "POST",
      headers: { "content-type": "application/json", origin },
      body: JSON.stringify({ credential }),
    }).catch(() => undefined),
  );
  const client = await connect(port, answer.headers.get("set-cookie").split(";")[0]);
  const stop = async (signal) => {
    client.close();
    child.kill(signal);
    await ended;
    running.delete(child);
  };
  return { client, stop, said: () => said };
}

/** What the agents heard: every program that started, and every message that one got. */
function heard(log) {
  const lines = NodeFS.existsSync(log)
    ? NodeFS.readFileSync(log, "utf8")
        .trim()
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line))
    : [];
  const messages = lines.filter(
    ({ kind, value }) =>
      kind === "text" ||
      (kind === "in" && (value.type === "user" || value.method === "turn/start")),
  );
  const conversations = lines.filter(
    ({ kind, value }) =>
      kind === "in" && /^thread\/(?:start|resume|fork)$/.test(value.method ?? ""),
  );
  return {
    starts: lines.filter(({ kind }) => kind === "start").length,
    messages: messages.length,
    titles: messages.filter(({ kind }) => kind === "text").length,
    conversations: conversations.length,
  };
}

/** Every file with its size, time and content. Reading a file changes none of these. */
function picture(folder) {
  const all = NodeFS.readdirSync(folder, { recursive: true, withFileTypes: true });
  return all
    .map((entry) => {
      const path = NodePath.join(entry.parentPath, entry.name);
      const { mtimeNs, size, mode } = NodeFS.lstatSync(path, { bigint: true });
      const hash = entry.isFile()
        ? NodeCrypto.createHash("sha256").update(NodeFS.readFileSync(path)).digest("hex")
        : "";
      return `${NodePath.relative(folder, path)} ${size} ${mode} ${mtimeNs} ${hash}`;
    })
    .sort();
}

const rows = (data, sql, ...values) => {
  const db = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"), {
    readOnly: true,
    timeout: 5000,
  });
  try {
    return db.prepare(sql).all(...values);
  } finally {
    db.close();
  }
};
const V2 = "orchestration_v2_projection_";
const left = (data) => {
  const [row] = rows(
    data,
    `SELECT (SELECT count(*) FROM ${V2}runs WHERE status IN ('preparing', 'starting', 'running', 'waiting', 'queued')) AS runs,
       (SELECT count(*) FROM orchestration_v2_effect_outbox WHERE status IN ('pending', 'running')) AS work,
       (SELECT count(*) FROM scheduled_tasks WHERE enabled = 1 OR next_run_at IS NOT NULL) AS tasks,
       (SELECT count(*) FROM ${V2}threads WHERE json_extract(payload_json, '$.limitRecovery') IS NOT NULL) AS limits`,
  );
  return { ...row };
};

const base = at("home");
const original = NodePath.join(base, "userdata");
const project = at("project");
const git = (...args) =>
  NodeChildProcess.execFileSync("git", ["-C", project, ...args], { encoding: "utf8" }).trim();

/** Threads in every state that a stop can leave, made by the server itself where it can. */
async function makeOriginal() {
  NodeFS.mkdirSync(NodePath.join(original, "secrets"), { recursive: true });
  NodeFS.mkdirSync(project);
  git("init", "-q", "-b", "main");
  git("config", "user.name", "a");
  git("config", "user.email", "a@example.invalid");
  NodeFS.writeFileSync(NodePath.join(project, "a.txt"), "a\n");
  git("add", ".");
  git("commit", "-qm", "first");
  NodeFS.writeFileSync(
    NodePath.join(original, "settings.json"),
    `// written by hand
{
  "autoResumeLimitedThreads": true,
  "worktreeCleanup": { "worktreeOnDelete": true },
  "cloudSpeechCredentials": { "openai": "${MARK}-speech" },
  "mcpServers": { "docs": { "url": "https://me:${MARK}@example.invalid/mcp", "headers": { "X-Own": "${MARK}-header" } } },
  "providerInstances": {
    "key_account": {
      "driver": "claudeAgent", "displayName": "With a key", "enabled": false,
      "config": { "launchArgs": "--settings '{\\"env\\":{\\"ANTHROPIC_AUTH_TOKEN\\":\\"${MARK}-args\\"}}'" },
      "environment": [
        { "name": "ANTHROPIC_API_KEY", "value": "${MARK}-plain" },
        { "name": "OTHER", "value": "stays" },
      ],
    },
    "own_folder": {
      "driver": "claudeAgent", "enabled": false,
      "config": { "homePath": ${JSON.stringify(NodePath.join(original, "claude-home"))} },
    },
  },
}
`,
  );
  NodeFS.writeFileSync(NodePath.join(original, "secrets", "provider-env-made-up.bin"), MARK);
  const { client, stop } = await start(original, 16801, at("original.ndjson"));
  const db = () => rows(original, `SELECT thread_id AS thread, status FROM ${V2}runs`);
  const projectId = uuid();
  await client.call("projects.mutate", {
    type: "project.create",
    commandId: uuid(),
    projectId,
    title: "project",
    workspaceRoot: project,
    createdAt: new Date().toISOString(),
  });
  const laptop = (await client.call("projects.ensureScratch", {})).projectId;
  const launch = async (driver, text, more) => {
    const made = await client.call("orchestration.launchThread", {
      commandId: uuid(),
      creationSource: "web",
      threadId: uuid(),
      projectId,
      title: text,
      generateTitle: false,
      modelSelection: {
        instanceId: driver,
        model: driver === "codex" ? "gpt-6-luna" : "claude-sonnet-5-6",
      },
      runtimeMode: "full-access",
      interactionMode: "default",
      workspaceStrategy: { type: "root" },
      initialMessage: { messageId: uuid(), text, attachments: [] },
      ...more,
    });
    return made.threadId;
  };
  const queue = (threadId, text) =>
    client.call("orchestration.dispatchCommand", {
      type: "message.dispatch",
      commandId: uuid(),
      threadId,
      createdBy: "user",
      creationSource: "web",
      messageId: uuid(),
      text,
      attachments: [],
      dispatchMode: { type: "queue_after_active" },
    });
  const done = await launch("codex", "hello", { projectId: laptop });
  const limited = await launch("claudeAgent", "limit");
  await until("the finished replies", () =>
    [done, limited].every((id) =>
      db().some((run) => run.thread === id && ["completed", "failed"].includes(run.status)),
    ),
  );
  const works = await Promise.all([
    launch("claudeAgent", "stream 4000 100"),
    launch("codex", "stream 4000 100"),
  ]);
  const asks = await launch("claudeAgent", "question");
  const approves = await launch("claudeAgent", "approve", { runtimeMode: "approval-required" });
  await until("the replies", () =>
    works.every((id) => db().some((run) => run.thread === id && run.status === "running")),
  );
  await until("the questions", () =>
    [asks, approves].every(
      (id) =>
        rows(
          original,
          `SELECT 1 FROM ${V2}runtime_requests WHERE thread_id = ? AND status = 'pending'`,
          id,
        ).length,
    ),
  );
  for (const id of works)
    for (const text of ["first in the queue", "second in the queue"]) await queue(id, text);
  await sleep(1000);
  return { client, stop, ids: { done, limited, works, asks, approves, projectId } };
}

/** What no stand-in can bring about: a due task, work that was cut off in the middle, a removal. */
function addTheRest({ done, limited, projectId }) {
  const db = new NodeSqlite.DatabaseSync(NodePath.join(original, "statev2.sqlite"));
  const now = new Date().toISOString();
  const past = new Date(Date.now() - 60_000).toISOString();
  db.prepare(
    `INSERT INTO scheduled_tasks (task_id, title, prompt, enabled, schedule_json, project_id, workspace_strategy_json,
       model_selection_json, runtime_mode, interaction_mode, created_by, creation_source, created_at, updated_at,
       next_run_at, last_run_status, run_count, webhook_token, webhook_secret)
     VALUES ('task', 'Each minute', 'do it', 1, '{"type":"interval","minutes":1}', ?, '{"type":"root"}',
       '{"instanceId":"codex","model":"gpt-6-luna"}', 'full-access', 'default', 'user', 'web', ?1, ?1, ?, 'never', 0, ?, ?)`.replaceAll(
      "?1",
      "?",
    ),
  ).run(projectId, now, now, past, `${MARK}-hook`, `${MARK}-hook-secret`);
  db.prepare(
    `UPDATE ${V2}threads SET payload_json = json_set(payload_json, '$.limitRecovery',
       json('{"runId":"r","resetAt":"${past}","autoResume":true,"snooze":false}')) WHERE thread_id = ?`,
  ).run(limited);
  // A title that was asked for.
  db.prepare(
    `INSERT INTO orchestration_v2_effect_outbox (effect_id, command_id, thread_id, effect_type, payload_json, status,
       available_at, created_at, updated_at) VALUES ('effect:c-title:thread-title.generate', 'c-title', ?,
       'thread-title.generate', '{"type":"thread-title.generate","kind":{"type":"conversation"}}', 'pending', ?, ?, ?)`,
  ).run(done, now, now, now);
  db.prepare(
    `UPDATE ${V2}threads SET payload_json = json_set(payload_json, '$.titleRegeneration',
       json('{"requestId":"c-title","startedAt":"${now}"}')) WHERE thread_id = ?`,
  ).run(done);
  // A reply that no model has read yet, as in data from before the server did that.
  db.prepare(
    `UPDATE ${V2}threads SET payload_json = json_remove(payload_json, '$.ending') WHERE thread_id = ?`,
  ).run(done);
  // Gaps in the numbers of the rows, because the search finds a message by its number.
  const [{ first }] = db.prepare(`SELECT min(rowid) AS first FROM ${V2}messages`).all();
  db.prepare(`UPDATE ${V2}messages SET rowid = rowid + 5000 WHERE rowid > ?`).run(first);
  db.exec(
    `INSERT INTO orchestration_v2_message_search(orchestration_v2_message_search) VALUES ('delete-all')`,
  );
  db.exec(
    `INSERT INTO orchestration_v2_message_search (rowid, text)
     SELECT rowid, json_extract(payload_json, '$.text') FROM ${V2}messages WHERE streaming = 0`,
  );
  db.close();
  // A worktree that was being removed: the next start on that folder deletes what is left of it.
  const tree = at("tree");
  git("worktree", "add", "-q", tree);
  const aside = `${tree}.removing-0a1b2c3d`;
  NodeFS.mkdirSync(NodePath.join(original, "removals"), { recursive: true });
  NodeFS.writeFileSync(
    NodePath.join(original, "removals", `${uuid()}.json`),
    JSON.stringify({
      folder: tree,
      aside,
      records: NodePath.join(project, ".git/worktrees/tree"),
      link: NodeFS.readFileSync(NodePath.join(tree, ".git"), "utf8"),
      forgotten: true,
    }),
  );
  NodeFS.renameSync(tree, aside);
  // One picture that a message names, one that nothing names, and a link out of the folder.
  const folder = NodePath.join(original, "attachments");
  NodeFS.mkdirSync(folder, { recursive: true });
  const used = `${done}-${uuid()}`;
  NodeFS.writeFileSync(NodePath.join(folder, `${used}.png`), "picture");
  NodeFS.writeFileSync(NodePath.join(folder, `pending-${uuid()}.png`), "never sent");
  const linked = `${done}-${uuid()}`;
  NodeFS.symlinkSync(
    NodePath.join(original, "secrets", "provider-env-made-up.bin"),
    NodePath.join(folder, `${linked}.png`),
  );
  const again = new NodeSqlite.DatabaseSync(NodePath.join(original, "statev2.sqlite"));
  again
    .prepare(
      `UPDATE ${V2}messages SET payload_json = json_set(payload_json, '$.attachments', json(?))
       WHERE thread_id = ? AND role = 'user'`,
    )
    .run(
      JSON.stringify([
        { id: used, name: "a.png", type: "image" },
        { id: linked, name: "b.png", type: "image" },
      ]),
      done,
    );
  again.exec("PRAGMA wal_checkpoint(TRUNCATE)");
  again.close();
  return { aside, used };
}

function refusals() {
  const no = (from, to, words) => {
    const { status, stderr } = NodeChildProcess.spawnSync(process.execPath, [tool, from, to], {
      encoding: "utf8",
    });
    NodeAssert.equal(status, 1, `it was allowed: ${to}`);
    NodeAssert.match(stderr, words);
  };
  NodeFS.mkdirSync(at("there"));
  no(original, at("there"), /exists already/);
  no(original, NodePath.join(original, "copy"), /inside the folder/);
  no(original, NodePath.join(base, "copy"), /beside the folder/);
  NodeFS.symlinkSync(original, at("link"));
  no(original, at("link", "copy"), /inside the folder/);
  no(at("link"), NodePath.join(original, "deep", "copy"), /inside the folder/);
  NodeFS.symlinkSync(base, at("base-link"));
  no(original, at("base-link", "copy"), /beside the folder/);
  // A link that leads to nothing yet, into the original.
  NodeFS.symlinkSync(NodePath.join(original, "new"), at("dangling"));
  no(original, at("dangling"), /exists already/);
  no(original, at(".t3", "copy"), /named \.t3/);
  no(at("there"), at("x", "copy"), /holds no/);
  NodeFS.mkdirSync(at("used", "window"), { recursive: true });
  no(original, at("used", "copy"), /already has a folder/);
  NodeAssert.ok(!NodeFS.existsSync(at("x")) && !NodeFS.existsSync(at("dangling")));
}

try {
  const { client, stop, ids } = await makeOriginal();
  // While its server writes: the copy is whole, and the original goes on.
  const busy = prepare(original, at("busy", "userdata"));
  NodeAssert.ok(left(busy.target).runs === 0 && left(original).runs > 0);
  NodeAssert.ok(busy.threads === 6);
  client.close();
  await stop("SIGKILL");
  const { aside, used } = addTheRest(ids);
  const before = left(original);
  console.log("in the original:", JSON.stringify(before));
  NodeAssert.ok(before.runs >= 8 && before.work >= 1 && before.tasks === 1 && before.limits === 1);

  // After a crash the log of SQLite is still there, after a usual end it is not.
  for (const [name, change] of [
    ["resting", () => {}],
    ["crashed", (db) => db.exec("PRAGMA user_version = 1")],
  ]) {
    const db = new NodeSqlite.DatabaseSync(NodePath.join(original, "statev2.sqlite"));
    change(db);
    if (name === "crashed") {
      const files = ["", "-wal", "-shm"].map(
        (end) => `${NodePath.join(original, "statev2.sqlite")}${end}`,
      );
      const kept = files.map((file) => NodeFS.readFileSync(file));
      db.close();
      files.forEach((file, index) => NodeFS.writeFileSync(file, kept[index]));
      NodeAssert.ok(NodeFS.statSync(files[1]).size > 0);
    } else db.close();
    const seen = picture(base);
    refusals.done ??= (refusals(), true);
    const made = NodeChildProcess.spawnSync(
      process.execPath,
      [tool, original, at(name, "userdata")],
      { encoding: "utf8" },
    );
    NodeAssert.equal(made.status, 0, made.stderr);
    if (name === "resting") console.log(made.stdout);
    NodeAssert.ok(
      !/queue|stream 4000|hello/.test(made.stdout.replaceAll("taken out of the queue", "")),
    );
    NodeAssert.deepEqual(picture(base), seen, "the original changed");
  }
  const copy = at("resting", "userdata");
  NodeAssert.deepEqual(left(copy), { runs: 0, work: 0, tasks: 0, limits: 0 });
  NodeAssert.deepEqual(NodeFS.readdirSync(copy).sort(), [
    "attachments",
    "earlier-scratch-folders",
    "settings.json",
    "statev2.sqlite",
  ]);
  NodeAssert.deepEqual(NodeFS.readdirSync(NodePath.join(copy, "attachments")), [`${used}.png`]);
  for (const file of ["settings.json", "statev2.sqlite"])
    NodeAssert.ok(
      !NodeFS.readFileSync(NodePath.join(copy, file)).includes(MARK),
      `a secret is in ${file}`,
    );
  const settings = JSON.parse(NodeFS.readFileSync(NodePath.join(copy, "settings.json"), "utf8"));
  const { key_account: key, own_folder: own } = settings.providerInstances;
  NodeAssert.equal(key.environment[1].value, "stays");
  NodeAssert.ok(key.environment[0].valueRedacted && own.config.homePath.startsWith(copy));
  NodeAssert.ok(settings.autoResumeLimitedThreads === false && settings.worktreeCleanup === null);
  const numbers = (data) =>
    rows(data, `SELECT rowid AS number, message_id AS id FROM ${V2}messages ORDER BY rowid`);
  NodeAssert.deepEqual(numbers(copy), numbers(original), "the search would find other messages");

  // The same folder without the changes shows what a start does by itself.
  const control = at("control", "userdata");
  NodeFS.cpSync(base, NodePath.dirname(control), { recursive: true, verbatimSymlinks: true });
  const logs = [at("copy.ndjson"), at("control.ndjson")];
  const servers = await Promise.all([start(copy, 16802, logs[0]), start(control, 16803, logs[1])]);
  await sleep(seconds * 1000);
  const [quiet, loud] = logs.map(heard);
  console.log(`after ${seconds} seconds, in the copy:   `, JSON.stringify(quiet));
  console.log(`after ${seconds} seconds, in the control:`, JSON.stringify(loud));
  NodeAssert.deepEqual(
    [quiet.messages, quiet.conversations],
    [0, 0],
    "an agent got a message in the copy",
  );
  NodeAssert.ok(
    loud.messages >= 3 && loud.titles >= 1,
    "the control shows nothing, so this check says nothing",
  );
  NodeAssert.ok(!NodeFS.existsSync(aside), "the control did not take up the removal");
  NodeAssert.equal(left(copy).runs, 0);
  // Every thread opens, and the search finds its messages.
  const [{ client: window }] = servers;
  const found = await window.call("orchestration.searchThreads", {
    query: "stream 4000",
    limit: 20,
  });
  NodeAssert.ok(JSON.stringify(found).includes("stream 4000"), "the search finds nothing");
  await Promise.all(servers.map(({ stop: end }) => end("SIGTERM")));
  console.log(
    "ok: no agent got a message in the copy, and the control shows that this check would see one",
  );
  NodeFS.rmSync(work, { recursive: true, force: true });
} catch (error) {
  console.log("FAILED", error.stack, `\nThe folder stays: ${work}`);
  process.exitCode = 1;
} finally {
  for (const child of running) child.kill("SIGKILL");
}
