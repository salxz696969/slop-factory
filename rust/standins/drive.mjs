#!/usr/bin/env node
// Holds the same conversations with the stand-in agents on any of the servers, and writes down the
// events each thread got, with ids and times replaced, so two servers can be compared with `diff`.
//   node drive.mjs <port> <bearer token or cookie> <statev2.sqlite> <output folder> [scenario...]
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import { connect } from "./client.mjs";

const [port, token, database, output, ...only] = process.argv.slice(2);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const MODELS = {
  claudeAgent: process.env.CLAUDE_MODEL ?? "claude-sonnet-5-6",
  codex: "gpt-6-luna",
};
const LIVE = ["preparing", "starting", "running", "waiting", "queued"];

class Conversation {
  constructor(client, db, projectId, instanceId, runtimeMode) {
    Object.assign(this, { client, db, projectId, runtimeMode, threadId: NodeCrypto.randomUUID() });
    this.modelSelection = { instanceId, model: MODELS[instanceId] };
  }
  command(command) {
    return this.client.call("orchestration.dispatchCommand", {
      commandId: NodeCrypto.randomUUID(),
      threadId: this.threadId,
      ...command,
    });
  }
  launch(text) {
    return this.client.call("orchestration.launchThread", {
      commandId: NodeCrypto.randomUUID(),
      creationSource: "web",
      threadId: this.threadId,
      projectId: this.projectId,
      title: text,
      generateTitle: false,
      modelSelection: this.modelSelection,
      runtimeMode: this.runtimeMode,
      interactionMode: "default",
      workspaceStrategy: { type: "root" },
      initialMessage: { messageId: NodeCrypto.randomUUID(), text, attachments: [] },
    });
  }
  say(text, deliveryIntent, dispatchMode = { type: "start_immediately" }) {
    return this.command({
      type: "message.dispatch",
      createdBy: "user",
      creationSource: "web",
      messageId: NodeCrypto.randomUUID(),
      text,
      attachments: [],
      titleSeed: text,
      modelSelection: this.modelSelection,
      dispatchMode,
      ...(dispatchMode.type === "queue_after_active"
        ? { explicitQueue: true }
        : { deliveryIntent: deliveryIntent ?? "auto" }),
    });
  }
  rows(table) {
    return this.db
      .prepare(
        `SELECT payload_json AS json FROM orchestration_v2_projection_${table} WHERE thread_id = ? ORDER BY rowid`,
      )
      .all(this.threadId)
      .map((row) => JSON.parse(row.json));
  }
  async until(what, test, limit = 15_000) {
    for (const end = Date.now() + limit; Date.now() < end; await sleep(50)) {
      const found = test();
      if (found) return found;
    }
    throw new Error(`waited too long for ${what}`);
  }
  idle(runs) {
    return this.until(`${runs} finished runs`, () => {
      const all = this.rows("runs");
      return all.length >= runs && all.every((run) => !LIVE.includes(run.status));
    });
  }
  running() {
    return this.until("text of a running reply", () =>
      this.rows("runs").some((run) => run.status === "running"),
    );
  }
  /** Goes on in a copy of the thread, from one of its runs or the newest one. */
  async fork(run, more) {
    const source = this.threadId;
    const target = NodeCrypto.randomUUID();
    await this.command({
      type: "thread.fork",
      createdBy: "user",
      creationSource: "web",
      sourceThreadId: source,
      targetThreadId: target,
      sourcePoint: run
        ? { type: "run", threadId: source, runId: run.id }
        : { type: "latest_stable" },
      ...more,
    });
    this.threadId = target;
    this.source = source;
  }
  async answer(more) {
    const request = await this.until("a question", () =>
      this.rows("runtime_requests").find((row) => row.status === "pending"),
    );
    await sleep(200);
    return this.command({
      type: "runtime-request.respond",
      requestId: request.id,
      ...more(request),
    });
  }
}

async function twoTurns(c) {
  await c.launch("the first word is apple");
  await c.idle(1);
  await sleep(300);
  await c.say("the second word is pear");
  await c.idle(2);
  await sleep(300);
}
async function recall(c) {
  await c.say("recall");
  await c.idle(1);
  await sleep(300);
  await c.say("recall");
  await c.idle(2);
}

const scenarios = {
  fork: [
    "full-access",
    async (c) => {
      await twoTurns(c);
      await c.fork();
      await recall(c);
    },
  ],
  forkEarlier: [
    "full-access",
    async (c) => {
      await twoTurns(c);
      await c.fork(c.rows("runs")[0]);
      await recall(c);
    },
  ],
  forkBusy: [
    "full-access",
    async (c) => {
      await twoTurns(c);
      const run = c.rows("runs")[1];
      await c.say("be slow");
      await c.running();
      await c.fork(run);
      await recall(c);
    },
  ],
  forkLost: [
    "full-access",
    async (c) => {
      await c.launch("forget it");
      await c.idle(1);
      await sleep(300);
      await c.fork();
      await recall(c);
    },
  ],
  sideChat: [
    "full-access",
    async (c) => {
      await twoTurns(c);
      await c.fork(undefined, { sideChat: true });
      await recall(c);
    },
  ],
  echo: [
    "full-access",
    async (c) => {
      await c.launch("hello there");
      await c.idle(1);
      await sleep(300);
      await c.say("and again");
      await c.idle(2);
    },
  ],
  tools: [
    "full-access",
    async (c) => {
      await c.launch("use tools");
      await c.idle(1);
    },
  ],
  todo: [
    "full-access",
    async (c) => {
      await c.launch("make a todo");
      await c.idle(1);
    },
  ],
  approve: [
    "approval-required",
    async (c) => {
      await c.launch("approve this");
      await c.answer(() => ({ decision: "accept" }));
      await c.idle(1);
    },
  ],
  approveAlways: [
    "approval-required",
    async (c) => {
      await c.launch("approve this");
      await c.answer(() => ({ decision: "acceptForSession" }));
      await c.idle(1);
    },
  ],
  decline: [
    "approval-required",
    async (c) => {
      await c.launch("approve this");
      await c.answer(() => ({ decision: "decline" }));
      await c.idle(1);
    },
  ],
  question: [
    "full-access",
    async (c) => {
      await c.launch("ask a question");
      await c.answer((request) => ({
        answers: {
          [(
            request.questions ??
            c.rows("turn_items").find((item) => item.type === "user_input_request").questions
          )[0].id]: "Blue",
        },
      }));
      await c.idle(1);
    },
  ],
  stop: [
    "full-access",
    async (c) => {
      await c.launch("be slow");
      await c.running();
      await sleep(1500);
      await c.command({ type: "thread.stop" });
      await c.idle(1);
      await sleep(300);
      await c.say("still there");
      await c.idle(2);
    },
  ],
  stopQuestion: [
    "approval-required",
    async (c) => {
      await c.launch("approve this");
      await c.until("a question", () => c.rows("runtime_requests").length);
      await c.command({ type: "thread.stop" });
      await c.idle(1);
    },
  ],
  steer: [
    "full-access",
    async (c) => {
      await c.launch("be slow");
      await c.running();
      await sleep(1500);
      await c.say("look here", "steer");
      await c.idle(1);
      await sleep(500);
      await c.idle(1);
    },
  ],
  queue: [
    "full-access",
    async (c) => {
      await c.launch("stream 40 80");
      await c.running();
      await sleep(500);
      await c.say("look here", undefined, { type: "queue_after_active" });
      await c.idle(2);
    },
  ],
  error: [
    "full-access",
    async (c) => {
      await c.launch("give an error");
      await c.idle(1);
      await sleep(300);
      await c.say("and now");
      await c.idle(2);
    },
  ],
  limit: [
    "full-access",
    async (c) => {
      await c.launch("hit the limit");
      await c.idle(1);
    },
  ],
  die: [
    "full-access",
    async (c) => {
      await c.launch("please die");
      await c.idle(1);
      await sleep(300);
      await c.say("and now");
      await c.idle(2);
    },
  ],
  delete: [
    "full-access",
    async (c) => {
      await c.launch("hello there");
      await c.idle(1);
      await c.command({ type: "thread.delete" });
    },
  ],
  actions: [
    "full-access",
    async (c) => {
      await c.launch("hello there");
      await c.idle(1);
      await sleep(1200);
      const at = new Date().toISOString();
      await c.command({ type: "thread.metadata.update", title: "A better name" });
      await c.command({ type: "thread.visit", visitedAt: at, opened: true });
      await c.command({ type: "thread.pin" });
      await c.command({ type: "thread.unpin" });
      await c.command({ type: "thread.settle" });
      await c.command({ type: "thread.unsettle", reason: "user" });
      await c.command({ type: "thread.archive" });
      await c.command({ type: "thread.unarchive" });
      await c.command({ type: "thread.runtime-mode.set", runtimeMode: "approval-required" });
      await c.command({ type: "thread.interaction-mode.set", interactionMode: "plan" });
    },
  ],
};

/** Names every id by the order it appears in, and drops what differs from run to run. */
function normalize(c, events) {
  const names = new Map();
  const text = (value) => {
    let out = value
      .replaceAll(c.threadId, "THREAD")
      .replaceAll(encodeURIComponent(c.threadId), "THREAD")
      .replaceAll(c.source ?? "no source", "SOURCE")
      .replaceAll(c.projectId, "PROJECT");
    if (/^\d{4}-\d\d-\d\dT[\d:.]+Z$/.test(out)) return "TIME";
    out = out.replace(
      /([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|(?<=(?:provider-thread|provider-turn|provider-session|toolu|msg|rs|exec|patch|node|provider)[:_-])[A-Za-z0-9]{20,24}\b)/g,
      (id) => {
        if (!names.has(id)) names.set(id, `ID${names.size + 1}`);
        return names.get(id);
      },
    );
    return out
      .replaceAll(/(scratch\/\d{4}-\d\d-\d\d-[a-z0-9-]*)/g, "scratch/FOLDER")
      .replaceAll(NodePath.dirname(NodePath.dirname(NodePath.resolve(database))), "HOME");
  };
  const walk = (value) =>
    typeof value === "string"
      ? text(value)
      : Array.isArray(value)
        ? value.map(walk)
        : value && typeof value === "object"
          ? Object.fromEntries(
              Object.entries(value)
                .toSorted(([a], [b]) => (a < b ? -1 : 1))
                .map(([key, entry]) => [
                  text(key),
                  /durationMs|estimated|At(Ms)?$/.test(key) && typeof entry === "number"
                    ? "N"
                    : walk(entry),
                ]),
            )
          : value;
  return events.map(walk);
}

const client = await connect(port, token);
const db = new NodeSqlite.DatabaseSync(database, { readOnly: true, timeout: 5000 });
let { projectId } = await client.call("projects.ensureScratch", {});
if (process.env.PROJECT) {
  // A folder of its own instead of "My laptop".
  const known = db
    .prepare(
      "SELECT project_id FROM projection_projects WHERE workspace_root = ? AND deleted_at IS NULL",
    )
    .get(process.env.PROJECT);
  projectId = known?.project_id ?? NodeCrypto.randomUUID();
  if (!known) {
    await client.call("projects.mutate", {
      type: "project.create",
      commandId: NodeCrypto.randomUUID(),
      projectId,
      title: NodePath.basename(process.env.PROJECT),
      workspaceRoot: process.env.PROJECT,
      createdAt: new Date().toISOString(),
    });
  }
}
NodeFS.mkdirSync(output, { recursive: true });
const providers = (process.env.PROVIDERS ?? "claudeAgent,codex").split(",");
const jobs = providers.flatMap((provider) =>
  (only.length ? only : Object.keys(scenarios)).map((name) => [provider, name]),
);
let failed = 0;
async function worker() {
  for (let job; (job = jobs.shift());) {
    const [provider, name] = job;
    const [mode, play] = scenarios[name];
    const c = new Conversation(client, db, projectId, provider, mode);
    let problem = "";
    try {
      await play(c);
      await sleep(900);
    } catch (error) {
      failed += 1;
      problem = `PROBLEM ${error.message}`;
    }
    const events = db
      .prepare(
        "SELECT event_type AS type, payload_json AS payload, metadata_json AS metadata, command_id AS command, actor_kind AS actor FROM orchestration_events WHERE stream_id = ? ORDER BY sequence",
      )
      .all(c.threadId)
      .map((row) => ({
        ...row,
        payload: JSON.parse(row.payload),
        metadata: JSON.parse(row.metadata),
      }));
    const lines = normalize(c, events).map((event) => JSON.stringify(event));
    NodeFS.writeFileSync(
      NodePath.join(output, `${provider}-${name}.ndjson`),
      `${lines.join("\n")}\n${problem}`,
    );
    console.log(
      problem ? "FAILED" : "ok    ",
      provider,
      name,
      `${lines.length} events`,
      c.threadId,
      problem,
    );
  }
}
// The threads of one Codex account share one program, so the one that ends it plays alone.
const alone = jobs.filter(([, name]) => name === "die");
jobs.splice(0, jobs.length, ...jobs.filter(([, name]) => name !== "die"));
await Promise.all(Array.from({ length: Number(process.env.WORKERS ?? 6) }, worker));
jobs.push(...alone);
await worker();
client.close();
process.exitCode = failed ? 1 : 0;
