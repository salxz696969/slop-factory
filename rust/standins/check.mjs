#!/usr/bin/env node
// Starts a server on a new folder and checks what a review found: wrong stops, lost messages,
// approvals that nobody gave, snapshots that hold too much. Each check is a thread of its own.
//   node standins/check.mjs [check...]    SERVER=target/release/slop-factory-server for another one
import * as NodeAssert from "node:assert/strict";
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import { connect } from "./client.mjs";

const here = import.meta.dirname;
const program = NodePath.resolve(
  process.env.SERVER ?? NodePath.join(here, "../target/debug/slop-factory-server"),
);
const port = Number(process.env.PORT ?? 16791);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const uuid = () => NodeCrypto.randomUUID();
const work = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-check-"));
const data = NodePath.join(work, "userdata");
const log = NodePath.join(work, "agents.ndjson");
const agent = (name) => {
  const file = NodePath.join(work, name);
  const script = NodePath.join(here, `${name}.mjs`);
  NodeFS.writeFileSync(file, `#!/bin/sh\nexec "${process.execPath}" "${script}" "$@"\n`, {
    mode: 0o755,
  });
  return file;
};
NodeFS.mkdirSync(data, { recursive: true });
const settings = NodePath.join(data, "settings.json");
/** An account of Claude with a plan that is used while it works. */
const live = (how) => ({
  driver: "claudeAgent",
  enabled: true,
  config: { binaryPath: agent("claude") },
  environment: [
    { name: "STANDIN_PLAN", value: "1" },
    { name: "STANDIN_USED", value: "0.2" },
    { name: "STANDIN_LIVE", value: how },
  ],
});
const accounts = {
  codex: { driver: "codex", enabled: true, config: { binaryPath: agent("codex") } },
  claudeAgent: { driver: "claudeAgent", enabled: true, config: { binaryPath: agent("claude") } },
  second: { driver: "claudeAgent", enabled: true, config: { binaryPath: agent("claude") } },
  // Has used nearly all of its plan.
  nearly: {
    driver: "claudeAgent",
    enabled: true,
    config: { binaryPath: agent("claude") },
    environment: [
      { name: "STANDIN_PLAN", value: "1" },
      { name: "STANDIN_USED", value: "0.97" },
    ],
  },
  // Has saved resets, and the answer to the first one gets lost.
  resets: {
    driver: "codex",
    enabled: true,
    config: { binaryPath: agent("codex"), homePath: NodePath.join(work, "resets-home") },
    environment: [
      { name: "STANDIN_PLAN", value: "1" },
      { name: "STANDIN_RESET_LOST", value: "1" },
    ],
  },
  tells: live("tells"),
  asked: live("asked"),
  refuses: live("refuses"),
  off: { driver: "codex", enabled: false, config: { binaryPath: agent("codex") } },
  // Writes the commit messages.
  writer: {
    driver: "codex",
    enabled: true,
    config: { binaryPath: agent("codex"), launchArgs: "-c not=used" },
    environment: [{ name: "T3CODE_CODEX_LAUNCH_ARGS", value: "-c daybreak=true" }],
  },
};
const sourceControlWriterModelSelection = { instanceId: "writer", model: "gpt-6-luna" };
NodeFS.writeFileSync(
  settings,
  JSON.stringify({ providerInstances: accounts, sourceControlWriterModelSelection }),
);

let said = "";
let server, ended;
function begin() {
  server = NodeChildProcess.spawn(program, ["--data-dir", data, "--port", String(port)], {
    env: {
      ...process.env,
      STANDIN_LOG: log,
      STANDIN_MEMORY: "1",
      CLAUDE_CONFIG_DIR: NodePath.join(work, "claude-home"),
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  for (const stream of [server.stdout, server.stderr])
    stream.on("data", (chunk) => (said += String(chunk)));
  ended = new Promise((resolve) => server.once("exit", resolve));
}
begin();

async function until(what, test, limit = 20_000) {
  for (const end = Date.now() + limit; Date.now() < end; await sleep(40)) {
    const found = await test();
    if (found) return found;
  }
  throw new Error(`waited too long for ${what}`);
}

async function signIn() {
  const credential = await until(
    "the pairing link",
    () => /token=([A-Za-z0-9]{8,})/.exec(said)?.[1],
  );
  const origin = `http://127.0.0.1:${port}`;
  const answer = await until("the sign-in", () =>
    fetch(`${origin}/api/auth/browser-session`, {
      method: "POST",
      headers: { "content-type": "application/json", origin },
      body: JSON.stringify({ credential }),
    }).catch(() => undefined),
  );
  return answer.headers.get("set-cookie").split(";")[0];
}

const MODELS = { claudeAgent: "claude-sonnet-5-6", codex: "gpt-6-luna" };
const LIVE = ["preparing", "starting", "running", "waiting"];
let client, cookie, db, scratch;

class Thread {
  constructor(driver, mode = "full-access", project = scratch) {
    Object.assign(this, { mode, project, id: uuid() });
    this.model = { instanceId: driver, model: MODELS[driver] ?? MODELS.claudeAgent };
  }
  command(command) {
    return client.call("orchestration.dispatchCommand", {
      commandId: uuid(),
      threadId: this.id,
      ...command,
    });
  }
  async launch(text, more) {
    const made = await client.call("orchestration.launchThread", {
      commandId: uuid(),
      creationSource: "web",
      threadId: this.id,
      projectId: this.project,
      title: text,
      generateTitle: false,
      modelSelection: this.model,
      runtimeMode: this.mode,
      interactionMode: "default",
      workspaceStrategy: { type: "root" },
      initialMessage: { messageId: uuid(), text, attachments: [] },
      ...more,
    });
    this.id = made.threadId;
    return made;
  }
  say(text, more) {
    return this.command({
      type: "message.dispatch",
      createdBy: "user",
      creationSource: "web",
      messageId: uuid(),
      text,
      attachments: [],
      modelSelection: this.model,
      dispatchMode: { type: "start_immediately" },
      deliveryIntent: "auto",
      ...more,
    });
  }
  /** A new thread that goes on from a run of this one. */
  async fork(run) {
    const next = new Thread(this.model.instanceId, this.mode, this.project);
    await client.call("orchestration.dispatchCommand", {
      type: "thread.fork",
      commandId: uuid(),
      sourceThreadId: this.id,
      targetThreadId: next.id,
      sourcePoint: { type: "run", threadId: this.id, runId: run.id },
      createdBy: "user",
      creationSource: "web",
    });
    return next;
  }
  queue(text, more) {
    const dispatchMode = { type: "queue_after_active" };
    return this.say(text, { deliveryIntent: undefined, dispatchMode, ...more });
  }
  rows(table) {
    return db
      .prepare(
        `SELECT payload_json AS json FROM orchestration_v2_projection_${table} WHERE thread_id = ? ORDER BY rowid`,
      )
      .all(this.id)
      .map((row) => JSON.parse(row.json));
  }
  runs() {
    return this.rows("runs").toSorted((a, b) => a.ordinal - b.ordinal);
  }
  items(type) {
    return this.rows("turn_items").filter((item) => item.type === type);
  }
  answers() {
    return this.items("assistant_message").map((item) => item.text);
  }
  finished(count) {
    return until(`${count} finished runs`, () => {
      const runs = this.runs();
      const open = runs.some((run) => LIVE.includes(run.status) || run.status === "queued");
      return runs.length >= count && !open && runs;
    });
  }
  busy(nth = 0) {
    return until("a running reply", () => {
      const run = this.runs()[nth];
      return run?.status === "running" && this.rows("provider_turns").length > nth && run;
    });
  }
  request() {
    return until("a question", () =>
      this.rows("runtime_requests").find((row) => row.status === "pending"),
    );
  }
}
/** Whether a thread still has to go back to an earlier point. */
const pending = (thread) =>
  db
    .prepare(
      `SELECT 1 FROM orchestration_v2_effect_outbox WHERE thread_id = ?
       AND effect_type = 'provider-thread.rollback' AND status IN ('pending', 'running')`,
    )
    .get(thread.id) !== undefined;
const refused = async (promise, words) => {
  const error = await promise.then(
    () => undefined,
    (error) => error,
  );
  NodeAssert.ok(error, "it was accepted");
  NodeAssert.match(error.message, words);
};
const heard = (test) =>
  NodeFS.readFileSync(log, "utf8")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line))
    .filter(test);
/** What Codex was given of the past, for each time. */
const injected = (thread) => {
  const known = thread.rows("provider_threads").map((one) => one.nativeThreadRef?.nativeId);
  return heard(
    ({ kind, value }) =>
      kind === "in" &&
      value.method === "thread/inject_items" &&
      known.includes(value.params.threadId),
  ).map(({ value }) => value.params.items.map((item) => item.content[0].text).join("\n"));
};
/** A project with a repository of one commit. */
async function project(name) {
  const folder = NodePath.join(work, name);
  NodeFS.mkdirSync(folder);
  const git = (...args) =>
    NodeChildProcess.execFileSync("git", ["-C", folder, ...args], { encoding: "utf8" }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "a");
  git("config", "user.email", "a@example.invalid");
  NodeFS.writeFileSync(NodePath.join(folder, "a.txt"), "a\n");
  git("add", ".");
  git("commit", "-qm", "first");
  const projectId = uuid();
  await client.call("projects.mutate", {
    type: "project.create",
    commandId: uuid(),
    projectId,
    title: name,
    workspaceRoot: folder,
    createdAt: new Date().toISOString(),
  });
  return { folder, git, projectId };
}
/** The snapshots of a thread, the one from before its first turn first. */
const points = (thread, count) =>
  until("the snapshots", () => {
    const all = thread.rows("checkpoints").filter((one) => one.status === "ready");
    return (
      all.length === count &&
      all
        .toSorted((a, b) => a.ordinalWithinScope - b.ordinalWithinScope)
        .map((one) => ({
          type: "checkpoint.rollback",
          scopeId: one.scopeId,
          checkpointId: one.id,
        }))
    );
  });
const inWorktree = { workspaceStrategy: { type: "worktree", baseRef: "main" } };
const both = (check) => async () => {
  await Promise.all([check("claudeAgent"), check("codex")]);
};

const checks = {
  async whatClaudeBringsIsListed() {
    const list = async () => {
      const { accounts } = await client.call("mcp.ofClaude", { project: "" });
      NodeAssert.ok(!JSON.stringify(accounts).includes("top-secret"));
      const { servers } = accounts.find((one) => one.id === "claudeAgent");
      return servers.map((one) => [one.title, one.status, one.scope, one.tools]);
    };
    NodeAssert.deepEqual(await list(), [
      ["notes", "needs-auth", "local", 0],
      ["Drawings", "connected", "claudeai", 2],
    ]);
    const one = { account: "claudeAgent", name: "notes", project: "" };
    const { page } = await client.call("mcp.signIn", one);
    NodeAssert.equal(page, "https://example.com/sign-in");
    await client.call("mcp.signedIn", one);
  },
  async backgroundWorkIsListed() {
    const thread = new Thread("claudeAgent");
    let shown = [];
    const rows = [];
    client
      .call("orchestration.subscribeShell", {}, (item) => {
        const row = item.thread ?? item.snapshot?.threads.find((one) => one.id === thread.id);
        if (row?.id === thread.id) rows.push((shown = row.pendingBackgroundTasks));
      })
      .catch(() => {});
    await thread.launch("background");
    await thread.finished(1);
    const [task] = await until("the work", () => shown.length && shown);
    NodeAssert.deepEqual(
      [task.kind, task.description, task.command],
      ["command", "Dev server", "npm run dev"],
    );
    await until("the end of it", () => !shown.length);
    // A new turn does not bring it back.
    await thread.say("hello");
    await thread.finished(2);
    await sleep(200);
    NodeAssert.deepEqual(shown, []);
  },
  async stopEndsWhatCodexLeftRunning() {
    const thread = new Thread("codex");
    await thread.launch("linger");
    const run = await thread.busy();
    await until("the command", () => thread.items("command_execution").length);
    await thread.command({ type: "run.interrupt", runId: run.id, reason: "check" });
    await thread.finished(1);
    const left = () => thread.rows("provider_threads").flatMap((one) => one.pendingBackgroundTasks);
    await until("an empty list", () => !left().length);
    await thread.say("hello");
    await thread.finished(2);
    NodeAssert.deepEqual(left(), []);
  },
  async sentNowIsReadAtOnce() {
    const thread = new Thread("claudeAgent");
    await thread.launch("stream 300 50");
    const run = await thread.busy();
    await until("the first words", () => thread.answers().at(-1));
    await thread.say("read this now");
    const label = () => thread.items("user_message").at(-1).status;
    await until("the message that waits", () => label() === "pending");
    await sleep(300);
    NodeAssert.equal(label(), "pending");
    await thread.command({ type: "run.read-now", runId: run.id });
    const runs = await thread.finished(1);
    NodeAssert.deepEqual(
      runs.map((one) => [one.id, one.status]),
      [[run.id, "completed"]],
    );
    const [cut, answer] = thread.answers();
    NodeAssert.ok(cut.split(" ").length < 200, "the reply before it went on");
    NodeAssert.equal(answer, "You said: read this now");
    NodeAssert.notEqual(label(), "pending");
    // Nothing runs any more that could read something.
    await refused(thread.command({ type: "run.read-now", runId: run.id }), /is not running/);
  },
  async claudeGoesBackInItsOwnConversation() {
    const { projectId } = await project("same-conversation");
    const thread = new Thread("claudeAgent", "full-access", projectId);
    await thread.launch("the number is 41");
    await thread.finished(1);
    await thread.say("the secret is 99");
    await thread.finished(2);
    const [, first] = await points(thread, 3);
    const back = () => thread.command({ ...first, commandId: uuid(), restoreFiles: false });
    const native = () => thread.rows("provider_threads")[0].nativeThreadRef?.nativeId;
    const known = native();
    await back();
    await until("the way back", () => thread.runs()[1].status === "rolled_back");
    const head = () => thread.rows("provider_threads")[0].nativeConversationHeadRef;
    NodeAssert.equal(head().nativeId, thread.rows("provider_turns")[0].nativeTurnRef.nativeId);
    await thread.say("recall");
    await thread.finished(3);
    NodeAssert.equal(thread.answers().at(-1), "I know: the number is 41");
    NodeAssert.deepEqual([native(), head()], [known, null]);
    // Another program goes on from the end, and does not know what was taken back either.
    await thread.command({ type: "thread.runtime-mode.set", runtimeMode: "approval-required" });
    await thread.say("recall");
    await thread.finished(4);
    NodeAssert.match(thread.answers().at(-1), /^I know: the number is 41 \| recall/);
    NodeAssert.doesNotMatch(thread.answers().at(-1), /99/);
    // Claude does not have that message any more, so a new conversation is told what was said.
    await back();
    await until("the way back", () => thread.runs()[3].status === "rolled_back");
    const projects = NodePath.join(work, "claude-home", "projects");
    const [file] = NodeFS.readdirSync(projects, { recursive: true }).filter((it) =>
      it.endsWith(`${known}.jsonl`),
    );
    const lines = NodeFS.readFileSync(NodePath.join(projects, file), "utf8").split("\n");
    const kept = lines.filter((line) => !line.includes(`"uuid":"${head().nativeId}"`));
    NodeAssert.equal(kept.length, lines.length - 1);
    NodeFS.writeFileSync(NodePath.join(projects, file), kept.join("\n"));
    await thread.say("which number");
    await thread.finished(5);
    NodeAssert.match(thread.answers().at(-1), /the number is 41[^]*which number/);
    NodeAssert.notEqual(native(), known);
    NodeAssert.equal(thread.rows("provider_threads")[0].nativeConversationHeadRef, null);
    NodeAssert.equal(thread.items("handoff").length + thread.items("system_notice").length, 1);
  },
  async tipsComeFromCountsOnly() {
    const ask = async (body) => {
      const answer = await fetch(`http://127.0.0.1:${port}/api/activity`, {
        method: "POST",
        headers: { "content-type": "application/json", cookie },
        body: JSON.stringify(body),
      });
      NodeAssert.equal(answer.status, 200);
      return answer.json();
    };
    const at = new Date().toISOString();
    const events = Array.from({ length: 60 }, () => ({
      at,
      type: "command",
      name: "terminal.toggle",
    }));
    events.push({
      at,
      type: "message",
      project: "Hidden",
      threadId: "Hidden",
      model: "m",
      account: "a",
    });
    await ask({ op: "log", events });
    const wanted = { op: "tips", ask: true, keys: { "terminal.toggle": "Ctrl+J" } };
    const asks = () =>
      heard(({ kind, value }) => kind === "text" && value.startsWith("You help one person"));
    // It waits until no agent works, and the other checks run at the same time.
    const found = await until(
      "the tip of the model",
      async () => {
        const { counts, suggested } = await ask(wanted);
        NodeAssert.equal(counts["terminal.toggle"].clicks, 60);
        return suggested[0];
      },
      60_000,
    );
    NodeAssert.deepEqual(found, {
      command: "terminal.toggle",
      reason: "You open it many times a day",
    });
    await ask(wanted);
    await sleep(500);
    NodeAssert.equal(asks().length, 1);
    NodeAssert.doesNotMatch(asks()[0].value, /Hidden/);
  },
  async theChosenContextReachesTheAgent() {
    const sized = (model, size) => ({
      ...model,
      options: [{ id: "contextLimit", value: String(size) }],
    });
    const claude = new Thread("claudeAgent");
    claude.model = sized(claude.model, 250_000);
    await claude.launch("hello");
    await claude.finished(1);
    claude.model = sized(claude.model, 50_000);
    await claude.say("again");
    await claude.finished(2);
    const id = claude.rows("provider_threads")[0].nativeThreadRef.nativeId;
    const starts = heard(
      ({ kind, value }) =>
        kind === "start" && value.args.some((arg) => arg.endsWith(id) && arg.startsWith("--")),
    ).map(({ value }) => JSON.parse(value.args[value.args.indexOf("--settings") + 1]));
    NodeAssert.deepEqual(
      starts.map((it) => [it.autoCompactWindow, it.env?.CLAUDE_CODE_AUTO_COMPACT_WINDOW]),
      // Claude takes nothing below 100,000, so that counts as no choice.
      [
        [250_000, "250000"],
        [undefined, undefined],
      ],
    );
    const codex = new Thread("codex");
    await codex.launch("remember the apple");
    await codex.finished(1);
    const plain = codex.model;
    codex.model = sized(plain, 600_000);
    await codex.say("recall");
    await codex.finished(2);
    codex.model = sized(plain, 900_000);
    await codex.say("once more");
    await codex.finished(3);
    // The number of Codex is 95% of the size. Too much for the model counts as no choice.
    NodeAssert.deepEqual(
      codex.rows("provider_turns").map((turn) => turn.tokenUsage.maxTokens),
      [258_400, 570_000, 258_400],
    );
    // It is the same conversation, also after it was opened again.
    NodeAssert.match(codex.answers()[1], /apple/);
    NodeAssert.equal(codex.rows("provider_threads").length, 1);
    NodeAssert.deepEqual(injected(codex), []);
  },
  async codexGoesOnAfterTheResetInItsMessage() {
    const thread = new Thread("codex");
    const minute = 60_000;
    const at = Math.floor((Date.now() + 5000) / minute) * minute;
    const time = new Date(at).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
    await thread.launch(`reach the limit at ${time.replace("\u202f", " ")}`);
    const [run] = await thread.finished(1);
    const [{ failure }] = thread.items("error");
    const resetAt = new Date(at + minute).toISOString();
    NodeAssert.deepEqual([failure.class, failure.resetAt], ["usage_limit", resetAt]);
    const limitRecovery = { runId: run.id, resetAt, autoResume: true };
    await thread.command({ type: "thread.metadata.update", limitRecovery });
    await until("the reset", () => thread.runs().length > 1, 80_000);
    NodeAssert.ok(Date.now() >= at + minute, "it went on too early");
    NodeAssert.equal((await thread.finished(2))[1].status, "completed");
  },
  async limitsFollowTheWork() {
    // An open window, which never asks for the limits by itself.
    const told = {};
    const listen = ({ payload, config }) => {
      for (const { instanceId, usageLimits } of (config ?? payload).providers ?? [])
        (told[instanceId] ??= []).push(
          usageLimits?.windows
            .filter(({ id }) => id === "five_hour" || id === "seven_day")
            .map(({ usedPercent }) => Math.round(usedPercent)),
        );
    };
    const window = await connect(port, cookie);
    window.call("subscribeServerConfig", {}, listen).catch(() => {});
    const hears = (account, ...used) =>
      until(`${used} of ${account}`, () =>
        told[account]?.some((one) => String(one) === String(used)),
      );
    /** How often the program with this message was asked for its limits. */
    const questions = (words) => {
      const [{ pid }] = heard(
        ({ kind, value }) =>
          kind === "in" && value.type === "user" && JSON.stringify(value).includes(words),
      );
      return heard((one) => one.pid === pid && one.value?.request?.subtype === "get_usage").length;
    };
    const works = async (account) => {
      const thread = new Thread(account, "approval-required");
      const words = `approve for ${account}`;
      const begun = Date.now();
      await hears(account, 20, 12);
      await thread.launch(words);
      // It waits for the person now, so the turn goes on.
      const { id } = await thread.request();
      await hears(account, 21, 13);
      NodeAssert.ok(LIVE.includes(thread.runs()[0].status));
      await thread.command({
        type: "runtime-request.respond",
        requestId: id,
        decision: "accept",
      });
      await thread.finished(1);
      await hears(account, 22, 14);
      await thread.say("and once more");
      const runs = await thread.finished(2);
      await hears(account, 23, 15);
      NodeAssert.deepEqual(
        runs.map((run) => run.status),
        ["completed", "completed"],
      );
      NodeAssert.equal(thread.answers()[0], "The tests passed.");
      return { asked: questions(words), breaths: Math.floor((Date.now() - begun) / 5000) };
    };
    const without = async () => {
      const thread = new Thread("claudeAgent");
      await thread.launch("tools without a plan");
      await thread.finished(1);
      await thread.say("and once more");
      await thread.finished(2);
      return questions("tools without a plan");
    };
    const [tells, asked, refuses, none] = await Promise.all([
      works("tells"),
      works("asked"),
      works("refuses"),
      without(),
    ]);
    window.close();
    // Once at the first answer, at each end, and between them only every five seconds.
    for (const { asked: count, breaths } of [tells, asked])
      NodeAssert.ok(count >= 3 && count <= 3 + breaths, `asked ${count} times`);
    // After an error it waits longer, also at the end of a turn.
    NodeAssert.ok(refuses.asked >= 1 && refuses.asked <= 1 + refuses.breaths / 2, "asked again");
    NodeAssert.equal(none, 0);
  },
  async aResetIsSpentOnlyOnce() {
    const limits = async (more = {}) => {
      const { providers } = await client.call("server.refreshProviders", more);
      return providers.find((one) => one.instanceId === "resets").usageLimits;
    };
    const spend = (instanceId = "resets") =>
      client.call("provider.consumeResetCredit", { instanceId });
    const before = await until("the limits", async () => {
      const known = await limits({ instanceId: "resets" });
      return known?.resetCredits && known;
    });
    NodeAssert.equal(before.resetCredits.availableCount, 2);
    await NodeAssert.rejects(spend(), /Codex could not redeem the reset credit/);
    // The next one repeats the lost request. A second window at the same time spends nothing.
    const both = await Promise.allSettled([spend(), spend()]);
    const told = both.map((one) => one.value?.outcome ?? /used .* already/.test(one.reason)).sort();
    NodeAssert.deepEqual(told, ["alreadyRedeemed", true]);
    NodeAssert.equal((await spend()).outcome, "reset");
    const asked = NodeFS.readFileSync(log, "utf8")
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
    const keys = asked.filter((one) => one.kind === "reset").map((one) => one.value.idempotencyKey);
    NodeAssert.ok(keys.length === 3 && keys[0] === keys[1] && keys[1] !== keys[2]);
    const after = await limits({ instanceId: "resets" });
    NodeAssert.deepEqual([after.resetCredits.availableCount, after.windows[0].usedPercent], [0, 0]);
    NodeAssert.equal((await spend()).outcome, "noCredit");
    await NodeAssert.rejects(spend("off"), /This provider is disabled/);
    await NodeAssert.rejects(spend("claudeAgent"), /Usage access/);
    await NodeAssert.rejects(spend("nobody"), /not found/);
  },
  async feedbackGoesOnlyToCodex() {
    const thread = new Thread("codex");
    const send = (of, reason) =>
      client.call("provider.uploadFeedback", { threadId: of.id, reason });
    await refused(send(thread), /No provider session has run/);
    await thread.launch("hello");
    await thread.finished(1);
    const [{ nativeThreadRef }] = thread.rows("provider_threads");
    const { nativeId } = nativeThreadRef;
    NodeAssert.deepEqual(await send(thread, "It was slow"), { feedbackId: nativeId });
    const [{ value }] = heard(({ value }) => value.method === "feedback/upload");
    NodeAssert.deepEqual(value.params, {
      classification: "bug",
      includeLogs: true,
      threadId: nativeId,
      reason: "It was slow",
    });
    await refused(send(thread, "fail"), /the report was not taken/);
    const other = new Thread("claudeAgent");
    await other.launch("hello");
    await other.finished(1);
    await refused(send(other), /does not support feedback uploads/);
  },
  async aNewBranchGetsAName() {
    const { git, projectId } = await project("names");
    const start = async (text, branch) => {
      const thread = new Thread("codex", "full-access", projectId);
      const strategy = { ...inWorktree.workspaceStrategy, ...(branch && { branch }) };
      await thread.launch(text, { workspaceStrategy: strategy });
      await thread.finished(1);
      const [{ branch: name }] = thread.rows("threads");
      NodeAssert.match(git("branch", "--list", name).toString(), /\S/);
      return { name, notices: thread.items("system_notice").map(({ title }) => title) };
    };
    const made = [await start("Ein Größe"), await start("Ein Größe"), await start("x", "my/own")];
    NodeAssert.deepEqual(
      made.map(({ name }) => name),
      ["slop/work-on-ein-grosse", "slop/work-on-ein-grosse-1", "my/own"],
    );
    const { name, notices } = await start("notitle");
    NodeAssert.match(name, /^slop\/[0-9a-f]{8}$/);
    NodeAssert.deepEqual(notices, ["Branch not renamed"]);
  },
  async threadsMoveBetweenProjects() {
    const [from, to] = [await project("from"), await project("to")];
    const move = (thread, target) =>
      client.call("threads.moveWorkspace", { threadId: thread.id, target });
    const there = { type: "project", projectId: to.projectId };
    const files = (folder) => NodeFS.readdirSync(folder).toSorted();
    await Promise.all(
      ["claudeAgent", "codex"].map(async (driver) => {
        const thread = new Thread(driver, "full-access", from.projectId);
        const { projection } = await thread.launch("hello", {
          workspaceStrategy: { type: "worktree", baseRef: "main" },
        });
        const own = projection.thread.worktreePath;
        await thread.finished(1);
        NodeFS.writeFileSync(NodePath.join(own, "not-committed.txt"), "mine\n");
        await thread.say("slow please");
        await refused(move(thread, there), /Finish or stop/);
        await thread.command({ type: "thread.stop" });
        await thread.finished(2);
        NodeAssert.deepEqual(await move(thread, there), {
          projectId: to.projectId,
          cwd: to.folder,
        });
        const [moved] = thread.rows("threads");
        NodeAssert.deepEqual(
          [moved.projectId, moved.worktreePath, moved.branch],
          [to.projectId, null, null],
        );
        // The worktree, its branch and what was not committed stay.
        NodeAssert.ok(files(own).includes("not-committed.txt"));
        NodeAssert.ok(from.git("worktree", "list").includes(NodePath.basename(own)));
        // The agent goes on in the other folder, and still knows what was said.
        await thread.say("recall");
        const [, , next] = await thread.finished(3);
        NodeAssert.equal(next.status, "completed");
        // Claude has its conversations by folder, so there it reads what was said.
        const read = heard(({ kind }) => kind === "in")
          .map(({ value }) => JSON.stringify(value))
          .filter((line) => line.includes("recall") && line.includes("hello"));
        const knows = driver === "codex" ? /hello/.test(thread.answers().at(-1)) : read.length > 0;
        NodeAssert.ok(knows, `${driver} forgot what was said`);
        NodeAssert.equal(
          thread.rows("checkpoint_scopes").find((scope) => scope.kind === "root_run").cwd,
          to.folder,
        );
        // And to "My laptop", with a folder of its own.
        const { cwd } = await move(thread, { type: "scratch" });
        NodeAssert.deepEqual(files(cwd), []);
        NodeAssert.deepEqual(await move(thread, { type: "scratch" }), { projectId: scratch, cwd });
        NodeAssert.equal(thread.rows("threads")[0].worktreePath, cwd);
      }),
    );
    NodeAssert.deepEqual(files(from.folder), [".git", "a.txt"]);
    NodeAssert.deepEqual(files(to.folder), [".git", "a.txt"]);
    const other = new Thread("codex", "full-access", from.projectId);
    await refused(move(other, there), /unavailable/);
    await other.launch("hello");
    await other.finished(1);
    await refused(move(other, { type: "project", projectId: uuid() }), /destination project/);
    await refused(other.command({ type: "thread.workspace.move" }), /does not do this yet/);
    NodeFS.renameSync(to.folder, `${to.folder}-away`);
    await refused(move(other, there), /directory is unavailable/);
    NodeFS.renameSync(`${to.folder}-away`, to.folder);
    NodeAssert.equal(other.rows("threads")[0].projectId, from.projectId);
  },
  async pastedSecretsBecomeFiles() {
    const store = (value) => client.call("secrets.storePasted", { threadId: uuid(), value });
    const [one, two] = [await store(" first "), await store("second")];
    NodeAssert.notEqual(one.file, two.file);
    // A Mac's temp folder goes by two names.
    const real = NodeFS.realpathSync(NodePath.join(data, "secrets", "files"));
    NodeAssert.equal(NodeFS.realpathSync(NodePath.dirname(one.file)), real);
    NodeAssert.match(NodePath.basename(one.file), /^[0-9a-f]{32}$/);
    NodeAssert.equal(NodeFS.readFileSync(one.file, "utf8"), "first");
    NodeAssert.equal(NodeFS.statSync(one.file).mode & 0o777, 0o600);
    await refused(store("  "), /./);
    await refused(client.call("projects.readFile", { cwd: data, relativePath: "secrets" }), /./);
  },
  async removalIsHeldBack() {
    const thread = new Thread("claudeAgent");
    await thread.launch("removal");
    await thread.finished(1);
    NodeAssert.deepEqual(thread.answers(), ["It was held back."]);
    NodeAssert.equal(thread.rows("runtime_requests").length, 0);
  },
  async rulesAskAlsoWithFullAccess() {
    const thread = new Thread("claudeAgent");
    await thread.launch("rule");
    const request = await thread.request();
    const [card] = thread.items("approval_request");
    NodeAssert.equal(card.fullAccessOverride, "ask_rule");
    NodeAssert.equal(card.options.length, 2);
    await thread.command({
      type: "runtime-request.respond",
      requestId: request.id,
      decision: "accept",
    });
    await thread.finished(1);
    NodeAssert.deepEqual(thread.answers(), ["It ran."]);
  },
  async networkQuestionNamesTheHost() {
    const thread = new Thread("codex");
    await thread.launch("network");
    const request = await thread.request();
    NodeAssert.match(thread.items("approval_request")[0].prompt, /network https example\.com/);
    await thread.command({
      type: "runtime-request.respond",
      requestId: request.id,
      decision: "decline",
    });
    await thread.finished(1);
    NodeAssert.deepEqual(thread.answers(), ["No network."]);
  },
  async standingApprovalEndsWithItsMode() {
    const thread = new Thread("codex", "auto-accept-edits");
    await thread.launch("approve this");
    const first = await thread.request();
    const answer = { type: "runtime-request.respond", decision: "acceptForSession" };
    await thread.command({ ...answer, requestId: first.id });
    await thread.finished(1);
    await thread.say("approve this");
    await thread.finished(2);
    NodeAssert.equal(thread.rows("runtime_requests").length, 1);
    await thread.command({ type: "thread.runtime-mode.set", runtimeMode: "approval-required" });
    await thread.say("approve this");
    const again = await thread.request();
    await thread.command({ ...answer, requestId: again.id });
    await thread.finished(3);
  },
  async unknownModesAreRefused() {
    const thread = new Thread("codex", "full");
    await refused(thread.launch("hello"), /Invalid input/);
    thread.mode = "full-access";
    await thread.launch("hello");
    await refused(
      thread.command({ type: "thread.runtime-mode.set", runtimeMode: "" }),
      /unknown access mode/,
    );
  },
  async resumeSaysWhatIsAllowed() {
    const thread = new Thread("codex", "approval-required");
    await thread.launch("hello");
    await thread.finished(1);
    await thread.command({ type: "provider-session.detach" });
    await sleep(500);
    await thread.say("again");
    await thread.finished(2);
    const native = thread.rows("provider_threads")[0].nativeThreadRef.nativeId;
    const [resume] = heard(
      ({ value }) => value?.method === "thread/resume" && value.params.threadId === native,
    );
    NodeAssert.equal(resume.value.params.sandbox, "read-only");
    NodeAssert.equal(resume.value.params.approvalPolicy, "untrusted");
  },
  forceStopKnowsItsRun: both(async (driver) => {
    const thread = new Thread(driver);
    await thread.launch("hello");
    const [old] = await thread.finished(1);
    await thread.say("be slow");
    const run = await thread.busy(1);
    const stop = (runId) =>
      client.call("orchestration.forceStopThread", { threadId: thread.id, runId });
    await refused(stop(old.id), /superseded/);
    NodeAssert.equal(thread.runs()[1].status, "running");
    await stop(run.id);
    await thread.finished(2);
    NodeAssert.equal(thread.runs()[1].status, "interrupted");
  }),
  async rejectedStartEndsTheRun() {
    const thread = new Thread("codex");
    await thread.launch("refuse");
    const [run] = await thread.finished(1);
    NodeAssert.equal(run.status, "failed");
    await thread.say("hello");
    await thread.finished(2);
  },
  async stopEndsWhatCodexLeftRunning() {
    const thread = new Thread("codex");
    await thread.launch("linger");
    await until("the command", () => thread.items("command_execution").length > 1);
    await thread.command({ type: "thread.stop" });
    await thread.finished(1);
    const native = thread.rows("provider_threads")[0].nativeThreadRef.nativeId;
    const ended = ({ value }) =>
      value?.method === "thread/backgroundTerminals/terminate" && value.params.threadId === native;
    await until("the end of the command", () => heard(ended).length === 1);
  },
  async planShowsWhileItIsWritten() {
    const thread = new Thread("codex");
    await thread.launch("propose", { interactionMode: "plan" });
    const plan = () => thread.items("proposed_plan")[0];
    const early = await until("the start of the plan", plan);
    NodeAssert.equal(early.streaming, true);
    NodeAssert.doesNotMatch(early.markdown, /done/);
    await thread.finished(1);
    NodeAssert.equal(thread.items("proposed_plan").length, 1);
    NodeAssert.equal(plan().streaming, false);
    NodeAssert.match(plan().markdown, /^# The plan[^]*- done$/);
    const [stored, ...more] = thread.rows("plans");
    NodeAssert.equal(more.length, 0);
    NodeAssert.equal(stored.id, plan().planId);
    NodeAssert.equal(stored.markdown, plan().markdown);
  },
  async unreadMessageGetsItsOwnRun() {
    const thread = new Thread("codex");
    await thread.launch("stream 20 60");
    await thread.busy();
    await thread.say("deaf");
    const runs = await thread.finished(2);
    NodeAssert.equal(runs[1].status, "completed");
    NodeAssert.equal(thread.items("user_message").length, 2);
    NodeAssert.ok(thread.items("user_message").every((item) => item.status === "completed"));
    NodeAssert.match(thread.answers()[1], /You said: deaf/);
  },
  async stopDropsAnUnreadMessage() {
    const thread = new Thread("codex");
    await thread.launch("be slow");
    await thread.busy();
    await thread.say("deaf");
    await sleep(300);
    await thread.command({ type: "thread.stop" });
    await thread.finished(1);
    await sleep(300);
    NodeAssert.equal(thread.runs().length, 1);
    NodeAssert.equal(thread.items("system_notice").at(-1).title, "Steer delivery not confirmed");
  },
  messageDuringTheStartReachesTheTurn: both(async (driver) => {
    const thread = new Thread(driver);
    await thread.launch("stream 30 60");
    await thread.say("look here", { deliveryIntent: "steer" });
    await thread.finished(1);
    await sleep(300);
    const runs = thread.runs().filter((run) => run.status !== "cancelled");
    NodeAssert.equal(runs.length, 1);
    NodeAssert.ok(thread.answers().some((text) => /look here/.test(text)));
  }),
  async answersStayInTheirThread() {
    const [asking, other] = [new Thread("claudeAgent", "approval-required"), new Thread("codex")];
    await Promise.all([asking.launch("approve this"), other.launch("hello")]);
    const request = await asking.request();
    const answer = { type: "runtime-request.respond", requestId: request.id, decision: "accept" };
    await refused(other.command(answer), /was not found/);
    NodeAssert.equal(asking.rows("runtime_requests")[0].status, "pending");
    await asking.command(answer);
    await asking.finished(1);
  },
  async launchAgainGivesTheSameThread() {
    const thread = new Thread("codex");
    const commandId = uuid();
    const first = await thread.launch("hello", { commandId, threadId: undefined });
    const again = await thread.launch("hello", { commandId, threadId: undefined });
    NodeAssert.equal(again.threadId, first.threadId);
    NodeAssert.ok(again.projection);
    const taken = new Thread("codex");
    await refused(taken.launch("hello", { threadId: first.threadId }), /"threadIdTaken":true/);
  },
  async archiveDropsWhatWaits() {
    const thread = new Thread("codex", "approval-required");
    await thread.launch("approve this");
    await thread.request();
    await thread.queue("later");
    await thread.command({ type: "thread.archive" });
    await thread.finished(2);
    NodeAssert.deepEqual(
      thread.runs().map((run) => run.status),
      ["interrupted", "cancelled"],
    );
    NodeAssert.equal(thread.rows("runtime_requests")[0].status, "cancelled");
    await thread.command({ type: "thread.unarchive" });
    await sleep(300);
    NodeAssert.equal(thread.runs()[1].status, "cancelled");
  },
  async accountsThatAreOffStayOff() {
    const thread = new Thread("off");
    await refused(thread.launch("hello"), /is disabled for project/);
    const used = new Thread("codex");
    await used.launch("hello");
    await used.finished(1);
    used.model = { instanceId: "off", model: MODELS.codex };
    await refused(used.say("again"), /is disabled for project/);
    // Turned off while a message waits for it.
    const account = (operation, enabled) =>
      client.call("server.updateSettings", {
        patch: {},
        providerInstanceMutation: {
          operation,
          instanceId: "late",
          instance: { driver: "codex", enabled, config: accounts.codex.config },
        },
      });
    await account("create", true);
    const late = new Thread("late");
    late.model.model = MODELS.codex;
    await late.launch("stream 40 60");
    await late.queue("tools");
    await account("update", false);
    const [first, second] = await late.finished(2);
    NodeAssert.equal(first.status, "completed");
    NodeAssert.equal(second.status, "failed");
    NodeAssert.match(late.items("error")[0].failure.message, /is disabled for project/);
  },
  async waitingMessagesKeepAThreadOpen() {
    const thread = new Thread("codex");
    await thread.launch("stream 80 60");
    await thread.queue("later");
    await refused(thread.command({ type: "thread.settle" }), /is still running/);
    await thread.command({ type: "thread.stop" });
    const stopped = () => !LIVE.includes(thread.runs()[0].status);
    await until("the stop", stopped);
    NodeAssert.equal(thread.runs()[0].status, "interrupted");
    await refused(thread.command({ type: "thread.settle" }), /has a queued message/);
    await thread.command({ type: "queued-run.cancel", runId: thread.runs()[1].id });
    await thread.command({ type: "thread.pin" });
    await thread.command({ type: "thread.settle" });
    const [stored] = thread.rows("threads");
    NodeAssert.equal(stored.settledOverride, "settled");
    NodeAssert.equal(stored.pinnedAt, null);
  },
  async waitingMessageTakesAnotherAccount() {
    const thread = new Thread("codex");
    await thread.launch("stream 20 60");
    await thread.queue("first");
    const [, waiting] = thread.runs();
    await thread.command({
      type: "queued-run.edit",
      runId: waiting.id,
      text: "changed",
      modelSelection: { instanceId: "second", model: MODELS.claudeAgent },
    });
    const runs = await thread.finished(2);
    NodeAssert.equal(runs[1].providerInstanceId, "second");
    NodeAssert.equal(runs[1].status, "completed");
    NodeAssert.match(thread.answers()[1], /changed/);
  },
  async waitingMessageFollowsTheThread() {
    const thread = new Thread("codex");
    await thread.launch("stream 20 60");
    await thread.queue("later", { modelSelection: undefined });
    const modelSelection = { instanceId: "codex", model: "gpt-6-sol" };
    await thread.command({ type: "thread.model-selection.set", modelSelection });
    const runs = await thread.finished(2);
    NodeAssert.equal(runs[1].modelSelection.model, "gpt-6-sol");
  },
  async snapshotHoldsOneTurn() {
    const { projectId } = await project("project");
    const thread = new Thread("codex", "full-access", projectId);
    await thread.launch("hello");
    await until("the first reply", () => thread.runs()[0]?.status === "completed");
    await thread.say("tools");
    await thread.finished(2);
    const changed = await until("both snapshots", () => {
      const found = thread.rows("checkpoints").filter((one) => one.ordinalWithinScope > 0);
      return (
        found.length === 2 && found.toSorted((a, b) => a.ordinalWithinScope - b.ordinalWithinScope)
      );
    });
    NodeAssert.deepEqual(
      changed.map((one) => one.files.map((file) => file.path)),
      [[], ["standin.txt"]],
    );
  },
  goesBackToAnEarlierPoint: both(async (driver) => {
    const { git, projectId } = await project(`back-${driver}`);
    const thread = new Thread(driver, "full-access", projectId);
    await thread.launch("the number is 41", {
      workspaceStrategy: { type: "worktree", baseRef: "main" },
    });
    await thread.finished(1);
    const folder = thread.rows("threads")[0].worktreePath;
    const file = NodePath.join(folder, "standin.txt");
    await thread.say("tools");
    await thread.finished(2);
    const points = await until("the snapshots", () => {
      const all = thread.rows("checkpoints").filter((one) => one.status === "ready");
      return (
        all.length === 3 && all.toSorted((a, b) => a.ordinalWithinScope - b.ordinalWithinScope)
      );
    });
    NodeAssert.ok(NodeFS.existsSync(file));
    NodeFS.writeFileSync(NodePath.join(folder, "a.txt"), "changed by hand\n");
    const back = { type: "checkpoint.rollback", scopeId: points[1].scopeId };
    await refused(thread.command({ ...back, checkpointId: "nothing" }), /was not found/);
    // Another thread in the same folder could lose its work.
    const beside = new Thread(driver, "full-access", projectId);
    await beside.launch("hello", {
      workspaceStrategy: { type: "existing_worktree", worktreePath: folder },
    });
    await beside.finished(1);
    const files = { ...back, checkpointId: points[1].id };
    await refused(thread.command(files), /requires an isolated worktree/);
    NodeAssert.ok(NodeFS.existsSync(file));
    await beside.command({ type: "thread.delete" });
    await thread.command(files);
    await until("the way back", () => thread.runs()[1].status === "rolled_back");
    NodeAssert.ok(!NodeFS.existsSync(file));
    NodeAssert.equal(NodeFS.readFileSync(NodePath.join(folder, "a.txt"), "utf8"), "a\n");
    NodeAssert.equal(thread.rows("threads")[0].rollbackFailure, null);
    // The agent knows what was said before that point, and nothing of what was taken back.
    await thread.say("which number");
    const runs = await until("the next reply", () => {
      const all = thread.runs();
      return all.length === 3 && all[2].status === "completed" && all;
    });
    NodeAssert.deepEqual(
      runs.map((run) => run.status),
      ["completed", "rolled_back", "completed"],
    );
    // Claude goes on in its own conversation, Codex takes it into its own record.
    if (driver === "claudeAgent")
      NodeAssert.equal(thread.answers().at(-1), "You said: which number");
    else NodeAssert.match(injected(thread).at(-1), /the number is 41/);
    const told = `${injected(thread).at(-1) ?? ""}\n${thread.answers().at(-1)}`;
    NodeAssert.doesNotMatch(told, /use tools/);
    await until("the new snapshot", () =>
      thread
        .rows("checkpoints")
        .some((one) => one.ordinalWithinScope === 3 && one.status === "ready"),
    );
    NodeAssert.equal(git("status", "--porcelain"), "");
    // To the very start, with the files left alone.
    NodeFS.writeFileSync(file, "mine");
    await thread.command({ ...back, checkpointId: points[0].id, restoreFiles: false });
    await until("the start", () => thread.runs().every((run) => run.status === "rolled_back"));
    NodeAssert.equal(NodeFS.readFileSync(file, "utf8"), "mine");
  }),
  async anotherAccountForgetsToo() {
    const { projectId } = await project("two-accounts");
    const thread = new Thread("claudeAgent", "full-access", projectId);
    await thread.launch("the number is 41", inWorktree);
    await thread.finished(1);
    await thread.say("the secret is 99");
    await thread.finished(2);
    thread.model = { instanceId: "codex", model: MODELS.codex };
    await thread.say("hello");
    await thread.finished(3);
    const [start, first] = await points(thread, 4);
    // The turn to go back to belongs to Claude.
    await refused(thread.command(first), /belongs to provider thread/);
    await thread.command(start);
    await until("the start", () => thread.runs().every((run) => run.status === "rolled_back"));
    thread.model = { instanceId: "claudeAgent", model: MODELS.claudeAgent };
    const known = thread.rows("provider_threads");
    NodeAssert.deepEqual(
      known.map((one) => one.nativeThreadRef),
      [null, null],
    );
    await until("the end of going back", () => !pending(thread));
    await thread.say("what now");
    const runs = await until("the reply", () => {
      const all = thread.runs();
      return all.length === 4 && all[3].status === "completed" && all;
    });
    NodeAssert.equal(runs[3].providerInstanceId, "claudeAgent");
    NodeAssert.doesNotMatch(thread.answers().at(-1), /secret is 99/);
  },
  async nothingOvertakesGoingBack() {
    const { projectId } = await project("overtaken");
    const thread = new Thread("codex", "full-access", projectId);
    await thread.launch("the number is 41", inWorktree);
    await thread.finished(1);
    await thread.say("the secret is 99");
    await thread.finished(2);
    const [, first] = await points(thread, 3);
    await thread.command(first);
    const modelSelection = { instanceId: "second", model: MODELS.claudeAgent };
    const wait = /finish rewinding before changing providers/;
    await refused(thread.command({ type: "thread.model-selection.set", modelSelection }), wait);
    await refused(thread.say("hello", { modelSelection }), wait);
    // With the same account it comes right after.
    await thread.say("recall");
    const runs = await until("the reply", () => {
      const all = thread.runs();
      return all.length === 3 && all[2].status === "completed" && all;
    });
    NodeAssert.equal(thread.rows("threads")[0].rollbackFailure, null);
    NodeAssert.equal(runs[1].status, "rolled_back");
    NodeAssert.match(thread.answers().at(-1), /the number is 41/);
    NodeAssert.doesNotMatch(thread.answers().at(-1), /secret is 99/);
  },
  async anotherThreadWaitsWhileFilesGoBack() {
    const { folder, git, projectId } = await project("slow-files");
    NodeFS.writeFileSync(NodePath.join(folder, ".gitattributes"), "a.txt filter=slow\n");
    git("add", ".");
    git("commit", "-qm", "slow");
    const thread = new Thread("codex", "full-access", projectId);
    await thread.launch("hello", inWorktree);
    await thread.finished(1);
    const [, first] = await points(thread, 2);
    const worktreePath = thread.rows("threads")[0].worktreePath;
    NodeFS.writeFileSync(NodePath.join(worktreePath, "a.txt"), "changed\n");
    // Longer than a start waits for its snapshot.
    git("config", "filter.slow.smudge", "sleep 7; cat");
    git("config", "filter.slow.clean", "cat");
    await thread.command(first);
    await sleep(700);
    const other = new Thread("codex", "full-access", projectId);
    await other.launch("tools", { workspaceStrategy: { type: "existing_worktree", worktreePath } });
    await other.finished(1);
    await until("the end of going back", () => !pending(thread));
    NodeAssert.equal(thread.rows("threads")[0].rollbackFailure, null);
    NodeAssert.equal(NodeFS.readFileSync(NodePath.join(worktreePath, "a.txt"), "utf8"), "a\n");
    NodeAssert.ok(NodeFS.existsSync(NodePath.join(worktreePath, "standin.txt")), "work was lost");
  },
  async forkKeepsWhatItsSourceTookBack() {
    const thread = new Thread("codex");
    await thread.launch("hello");
    await thread.finished(1);
    await thread.say("the number is 41");
    await thread.finished(2);
    const next = await thread.fork(thread.runs()[1]);
    const back = await until("the first snapshot", () =>
      thread.rows("checkpoints").find((one) => one.ordinalWithinScope === 1),
    );
    await thread.command({
      type: "checkpoint.rollback",
      scopeId: back.scopeId,
      checkpointId: back.id,
      restoreFiles: false,
    });
    await until("the way back", () => thread.runs()[1].status === "rolled_back");
    await next.say("recall");
    await next.finished(1);
    NodeAssert.match(next.answers()[0], /the number is 41/);
  },
  async forkIsCopiedByTheAgent() {
    for (const agent of ["codex", "claudeAgent"]) {
      const thread = new Thread(agent);
      await thread.launch("the number is 41");
      await thread.finished(1);
      await thread.say("the secret is 99");
      await thread.finished(2);
      const next = await thread.fork(thread.runs()[0]);
      await next.say("recall");
      await next.finished(1);
      NodeAssert.equal(next.answers()[0], "I know: the number is 41");
      // One that the agent lost is told instead, and the thread says so.
      const lost = new Thread(agent);
      await lost.launch("forget it");
      await lost.finished(1);
      const told = await lost.fork(lost.runs()[0]);
      await told.say("recall");
      await told.finished(1);
      await told.say("recall");
      await told.finished(2);
      NodeAssert.match(told.answers()[1], /Context handoff[^]*forget it/);
      const notice = told.rows("turn_items").filter((item) => item.type === "system_notice");
      NodeAssert.match(notice[0]?.message, /Could not fork the source conversation natively/);
    }
  },
  async sharedFoldersGoBackWithoutFiles() {
    const { folder, projectId } = await project("shared");
    const thread = new Thread("codex", "full-access", projectId);
    await thread.launch("tools");
    await thread.finished(1);
    const start = await until("the snapshots", () => {
      const all = thread.rows("checkpoints").filter((one) => one.status === "ready");
      return all.length === 2 && all.find((one) => one.ordinalWithinScope === 0);
    });
    const back = { type: "checkpoint.rollback", scopeId: start.scopeId, checkpointId: start.id };
    await refused(thread.command(back), /requires an isolated worktree/);
    await thread.command({ ...back, restoreFiles: false });
    await until("the way back", () => thread.runs()[0].status === "rolled_back");
    NodeAssert.ok(NodeFS.existsSync(NodePath.join(folder, "standin.txt")));
  },
  filesOfAnAnswerArrive: both(async (driver) => {
    const thread = new Thread(driver);
    await thread.launch("ask a question");
    const request = await thread.request();
    const bytes = Buffer.from("some notes");
    const upload = await client.call("attachments.createUploadUrl", {
      type: "file",
      name: "notes.txt",
      mimeType: "text/plain",
      sizeBytes: bytes.length,
    });
    const sent = await fetch(new URL(upload.relativeUrl, `http://127.0.0.1:${port}`), {
      method: "POST",
      headers: { "content-type": "text/plain" },
      body: bytes,
    });
    NodeAssert.ok(sent.ok, `upload ${sent.status}`);
    const [{ id }] = thread.items("user_input_request")[0].questions;
    const file = { type: "file", id: upload.attachmentId, name: "notes.txt" };
    await thread.command({
      type: "runtime-request.respond",
      requestId: request.id,
      answers: { [id]: "Blue" },
      attachmentsByQuestionId: {
        [id]: [{ ...file, mimeType: "text/plain", sizeBytes: bytes.length }],
      },
    });
    await thread.finished(1);
    const [reply] = thread.answers();
    NodeAssert.match(reply, /Blue/);
    const [, path] = /notes\.txt\\?": \\?"([^"\\]+)/.exec(reply) ?? [];
    NodeAssert.equal(NodeFS.readFileSync(path, "utf8"), "some notes");
  }),
  async worktreeGoesAfterItsThread() {
    const { folder, git, projectId } = await project("trees");
    const thread = new Thread("codex", "full-access", projectId);
    await thread.launch("tools", { workspaceStrategy: { type: "worktree", baseRef: "main" } });
    await thread.finished(1);
    const path = thread.rows("threads")[0].worktreePath;
    NodeAssert.ok(NodeFS.existsSync(NodePath.join(path, "standin.txt")));
    // What a link in it leads to belongs to someone else.
    const outside = NodePath.join(work, "outside");
    NodeFS.mkdirSync(outside);
    NodeFS.writeFileSync(NodePath.join(outside, "keep.txt"), "keep");
    NodeFS.symlinkSync(outside, NodePath.join(path, "link"));
    const remove = (more) =>
      client.call("vcs.removeWorktree", { cwd: folder, path, force: true, ...more });
    await refused(remove(), /still used by a thread/);
    await thread.command({ type: "thread.delete" });
    await refused(remove({ force: false }), /modified or untracked/);
    await refused(remove({ path: folder }), /still used by the project/);
    await refused(remove({ path: outside }), /not a working tree/);
    // A name like that of a folder that is being removed does not make it one.
    const alike = `${path}.removing-12345678`;
    NodeFS.mkdirSync(alike);
    NodeFS.writeFileSync(NodePath.join(alike, "mine.txt"), "mine");
    await remove();
    NodeAssert.equal(NodeFS.readFileSync(NodePath.join(alike, "mine.txt"), "utf8"), "mine");
    NodeAssert.ok(!NodeFS.existsSync(path));
    NodeAssert.equal(NodeFS.readFileSync(NodePath.join(outside, "keep.txt"), "utf8"), "keep");
    NodeAssert.equal(git("worktree", "list").split("\n").length, 1);
    await remove();
  },
  async commitsAndPushes() {
    const { folder, git } = await project("commits");
    git("init", "-q", "--bare", NodePath.join(work, "commits.git"));
    git("remote", "add", "origin", NodePath.join(work, "commits.git"));
    NodeFS.writeFileSync(NodePath.join(folder, "b.txt"), "b\n");
    const run = async (action, more) => {
      const events = [];
      const input = { actionId: uuid(), cwd: folder, action, ...more };
      await client.call("git.runStackedAction", input, (event) => events.push(event));
      return events;
    };
    const events = await run("commit_push", { featureBranch: true, expectedBranch: "main" });
    NodeAssert.deepEqual(events[0].phases, ["branch", "commit", "push"]);
    const { result } = events.at(-1);
    NodeAssert.equal(result.branch.name, "feature/new-things");
    NodeAssert.equal(result.commit.subject, "Add what is new");
    // A model without Daybreak wrote it, although the account asks for that.
    const asked = heard(({ kind, value }) => kind === "start" && value.args.includes("exec"));
    // The same account names the branches of the other checks, which run at the same time.
    const own = asked.filter(
      ({ value }) => value.args.includes("daybreak=true") && !value.args.includes("branch_name"),
    );
    NodeAssert.ok(own.length === 1 && !own[0].value.args.includes("not=used"));
    NodeAssert.equal(result.push.upstreamBranch, "origin/feature/new-things");
    NodeAssert.equal(
      git("log", "--format=%s", "origin/feature/new-things"),
      "Add what is new\nfirst",
    );
    const again = (await run("commit", { commitMessage: "x" })).at(-1).result;
    NodeAssert.equal(again.commit.status, "skipped_no_changes");
    await refused(run("create_pr"), /cannot make pull requests yet/);
    await refused(run("push", { expectedBranch: "main" }), /no longer checked out/);
  },
  async anotherAgentKnowsWhatWasDone() {
    const thread = new Thread("codex");
    await thread.launch("use tools");
    await thread.finished(1);
    const [codex, claude] = [thread.model, new Thread("claudeAgent").model];
    thread.model = claude;
    await thread.say("hello claude");
    await thread.finished(2);
    // Claude reads it before the message: the talk, the command with its output, and the files.
    const told = thread.answers().at(-1);
    NodeAssert.match(told, /Context handoff \(full_thread_summary\)[^]*use tools[^]*Exit code: 0/);
    NodeAssert.match(told, /File change: [^]*User message:\nhello claude$/);
    thread.model = codex;
    await thread.say("back again");
    await thread.finished(3);
    // Codex goes on with its own conversation, and only gets what it missed.
    NodeAssert.equal(thread.answers().at(-1), "You said: back again");
    NodeAssert.equal(injected(thread).length, 1);
    NodeAssert.match(injected(thread)[0], /delta_since_target_last_seen[^]*hello claude/);
    const lines = thread.items("handoff");
    NodeAssert.deepEqual(
      lines.map((line) => [line.fromProviderInstanceIds[0], line.toProviderInstanceId]),
      [
        ["codex", "claudeAgent"],
        ["claudeAgent", "codex"],
      ],
    );
    const kept = thread.rows("context_handoffs");
    NodeAssert.deepEqual(
      kept.map((one) => [
        one.coveredRunOrdinals.from,
        one.coveredRunOrdinals.to,
        one.delivery.status,
      ]),
      [
        [1, 1, "inline"],
        [2, 2, "injected"],
      ],
    );
    NodeAssert.deepEqual(
      thread.runs().map((run) => run.contextHandoffId),
      [null, kept[0].id, kept[1].id],
    );
    await thread.say("and now");
    await thread.finished(4);
    NodeAssert.equal(injected(thread).length, 1);
  },
  async forkOfAForkKeepsItsHistory() {
    const first = new Thread("codex");
    await first.launch("the number is 41");
    await first.finished(1);
    const fork = async (from) => {
      const next = new Thread("codex");
      await client.call("orchestration.dispatchCommand", {
        type: "thread.fork",
        commandId: uuid(),
        sourceThreadId: from.id,
        targetThreadId: next.id,
        sourcePoint: { type: "run", runId: from.runs()[0].id },
        title: "a fork",
        createdBy: "user",
        creationSource: "web",
        modelSelection: next.model,
      });
      return next;
    };
    const second = await fork(first);
    await second.say("recall");
    await second.finished(1);
    NodeAssert.match(second.answers()[0], /the number is 41/);
    NodeAssert.equal(injected(second).length, 0);
    NodeAssert.equal(second.items("handoff").length, 0);
    // With another agent the thread says in front of the message where it comes from.
    const other = await fork(first);
    other.model = new Thread("claudeAgent").model;
    await other.say("hello");
    await other.finished(1);
    NodeAssert.match(other.answers()[0], /the number is 41/);
    const [line] = other.items("handoff");
    NodeAssert.equal(line.title, "Fork context");
    NodeAssert.ok(line.ordinal < other.items("user_message")[0].ordinal);
    await other.command({ type: "thread.delete" });
    const third = await fork(second);
    await second.command({ type: "thread.delete" });
    await first.command({ type: "thread.delete" });
    NodeAssert.equal(first.runs().length, 1);
    NodeAssert.equal(first.answers().length, 1);
    await third.command({ type: "thread.delete" });
    const left = () => first.runs().length + second.runs().length;
    await until("the end of what nobody shows", () => left() === 0);
  },
  async closedWindowLosesNothing() {
    const threads = Array.from({ length: 12 }, () => new Thread("codex"));
    await Promise.all(
      threads.map(async (thread, index) => {
        const window = await connect(port, cookie);
        window
          .call("orchestration.launchThread", {
            commandId: uuid(),
            creationSource: "web",
            threadId: thread.id,
            projectId: scratch,
            title: "closed",
            generateTitle: false,
            modelSelection: thread.model,
            runtimeMode: thread.mode,
            interactionMode: "default",
            workspaceStrategy: { type: "root" },
            initialMessage: { messageId: uuid(), text: "hello", attachments: [] },
          })
          .catch(() => {});
        for (const end = performance.now() + index * 2; performance.now() < end;)
          await Promise.resolve();
        window.close();
      }),
    );
    await sleep(1000);
    const stored = threads.filter((thread) => thread.rows("threads").length);
    NodeAssert.ok(stored.length > 0);
    // What is stored also happens.
    await Promise.all(stored.map((thread) => thread.finished(1)));
  },
  async deletedThreadLeavesNoTerminal() {
    const thread = new Thread("codex");
    await thread.launch("hello");
    await thread.finished(1);
    const mark = NodePath.join(work, "terminal-mark");
    await client.call("terminal.open", {
      threadId: thread.id,
      terminalId: "term-1",
      cwd: thread.rows("threads")[0].worktreePath,
      cols: 80,
      rows: 24,
    });
    await client.call("terminal.write", {
      threadId: thread.id,
      terminalId: "term-1",
      data: `sh -c 'echo $$ > ${mark}; exec sleep 300'\r`,
    });
    const pid = await until("the command", () => {
      const text = NodeFS.existsSync(mark) ? NodeFS.readFileSync(mark, "utf8").trim() : "";
      return text && Number(text);
    });
    await thread.command({ type: "thread.delete" });
    await until("the end of the command", () => {
      try {
        process.kill(pid, 0);
        return false;
      } catch {
        return true;
      }
    });
  },
};

/** These end the server in the middle of its work, so they run by themselves, after the others. */
const crash = async (meanwhile = () => {}) => {
  client.close();
  server.kill("SIGKILL");
  await ended;
  meanwhile();
  begin();
};
const alone = {
  async limitedThreadsTakeTheNextAccount() {
    const model = (instanceId) => ({ instanceId, model: MODELS.claudeAgent });
    const waits = new Thread("claudeAgent");
    await waits.launch("reach the limit");
    await waits.finished(1);
    // Only after an answer does it say how much it has used.
    const near = new Thread("nearly");
    await near.launch("hello");
    await near.finished(1);
    await client.call("server.updateSettings", {
      patch: { accountPriority: ["nearly", "claudeAgent", "off", "second"].map(model) },
    });
    // The one from before the list was made was stopped a moment ago, so it goes on too.
    const thread = new Thread("claudeAgent");
    await thread.launch("reach the limit");
    for (const it of [waits, thread]) {
      const runs = await it.finished(2);
      NodeAssert.deepEqual(
        runs.map((run) => [run.providerInstanceId, run.status]),
        [
          ["claudeAgent", "failed"],
          ["second", "completed"],
        ],
      );
      NodeAssert.equal(it.rows("threads")[0].modelSelection.instanceId, "second");
    }
    // An account that is nearly used is left between two messages, and only once.
    const account = () => near.rows("threads")[0].modelSelection.instanceId;
    await until("the other account", () => account() === "second");
    await near.command({ type: "thread.model-selection.set", modelSelection: near.model });
    await sleep(4000);
    NodeAssert.equal(account(), "nearly");
    NodeAssert.equal(near.runs().length, 1);
    await client.call("server.updateSettings", { patch: { accountPriority: [] } });
  },
  async goesOnAfterTheReset(connectAgain) {
    const thread = new Thread("claudeAgent");
    await thread.launch("reach the limit");
    const [run] = await thread.finished(1);
    // What the server still stores about the run after its end.
    await sleep(1000);
    const ago = (seconds) => new Date(Date.now() - seconds * 1000).toISOString();
    const resetAt = ago(1);
    await crash(() => {
      const writer = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"));
      const change = (table, values, ...where) =>
        writer
          .prepare(
            `UPDATE orchestration_v2_projection_${table} SET payload_json = json_set(payload_json, ${values}) WHERE ${where[0]}`,
          )
          .run(...where.slice(1));
      writer
        .prepare("UPDATE orchestration_v2_projection_runs SET completed_at = ? WHERE run_id = ?")
        .run(ago(600), run.id);
      change("runs", "'$.completedAt', ?", "run_id = ?", ago(600), run.id);
      change(
        "turn_items",
        "'$.failure.resetAt', ?",
        "type = 'error' AND run_id = ?",
        resetAt,
        run.id,
      );
      const recovery = JSON.stringify({ runId: run.id, resetAt, autoResume: true, snooze: false });
      change("threads", "'$.limitRecovery', json(?)", "thread_id = ?", recovery, thread.id);
      writer.close();
    });
    await connectAgain();
    const runs = await thread.finished(2);
    NodeAssert.deepEqual(
      runs.map((it) => [it.providerInstanceId, it.status]),
      [
        ["claudeAgent", "failed"],
        ["claudeAgent", "completed"],
      ],
    );
  },
  async goesBackOnlyOnce(connectAgain) {
    const { git, projectId } = await project("once");
    const thread = new Thread("codex", "full-access", projectId);
    await thread.launch("hello", inWorktree);
    await thread.finished(1);
    await thread.say("tools");
    await thread.finished(2);
    const [, first] = await points(thread, 3);
    const refs = () => git("for-each-ref", "--format=%(refname)", "refs/t3").split("\n").length;
    await thread.command(first);
    await until("the way back", () => !pending(thread));
    NodeAssert.equal(refs(), 2);
    const file = NodePath.join(thread.rows("threads")[0].worktreePath, "a.txt");
    // As if the server ended after the records were stored and before the work was closed.
    await crash(() => {
      const writer = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"));
      const changed = writer
        .prepare(
          `UPDATE orchestration_v2_effect_outbox SET status = 'pending', completed_at = NULL
           WHERE thread_id = ? AND effect_type = 'provider-thread.rollback'`,
        )
        .run(thread.id);
      writer.close();
      NodeAssert.equal(changed.changes, 1);
      const [, kept] = git("for-each-ref", "--format=%(refname)", "refs/t3").split("\n");
      git("update-ref", kept.replace(/1$/, "2"), "HEAD");
      NodeFS.writeFileSync(file, "written while it was off\n");
    });
    await connectAgain();
    await until("the end of going back", () => !pending(thread));
    NodeAssert.equal(NodeFS.readFileSync(file, "utf8"), "written while it was off\n");
    NodeAssert.equal(thread.rows("threads")[0].rollbackFailure, null);
    NodeAssert.equal(refs(), 2);
  },
  async worktreeComesBackAfterACrash(connectAgain) {
    const { git, folder } = await project("cut-short");
    const tree = NodePath.join(work, "cut-short-tree");
    git("worktree", "add", "-q", tree);
    const aside = `${tree}.removing-0a1b2c3d`;
    const record = {
      folder: tree,
      aside,
      records: NodePath.join(folder, ".git/worktrees/cut-short-tree"),
      link: NodeFS.readFileSync(NodePath.join(tree, ".git"), "utf8"),
      forgotten: false,
    };
    NodeFS.mkdirSync(NodePath.join(data, "removals"), { recursive: true });
    const file = NodePath.join(data, "removals", `${uuid()}.json`);
    NodeFS.writeFileSync(file, JSON.stringify(record));
    NodeFS.renameSync(tree, aside);
    await crash();
    await connectAgain();
    NodeAssert.ok(NodeFS.existsSync(NodePath.join(tree, "a.txt")));
    // The files of one that Git forgot go away.
    NodeFS.writeFileSync(file, JSON.stringify({ ...record, forgotten: true }));
    NodeFS.renameSync(tree, aside);
    await crash();
    await connectAgain();
    await until("the end of the files", () => !NodeFS.existsSync(aside));
    await until("the end of the record", () => !NodeFS.existsSync(file));
  },
  async goesOnAfterTwoCrashes(connectAgain) {
    const { projectId } = await project("stays-stopped");
    await client.call("server.updateSettings", {
      patch: {
        projectSettingsOverrides: { [projectId]: { continueThreadsAfterServerUpdate: false } },
      },
    });
    const threads = [
      new Thread("codex"),
      new Thread("claudeAgent"),
      new Thread("codex", "full-access", projectId),
    ];
    await Promise.all(threads.map((thread) => thread.launch("be slow")));
    await Promise.all(threads.map((thread) => thread.busy()));
    await crash();
    // The second one comes after the message that lets a thread go on is stored, and before the
    // agent has it.
    const [first] = threads;
    for (const end = Date.now() + 20_000; first.runs().length < 2; await sleep(1))
      NodeAssert.ok(Date.now() < end, "it did not go on");
    NodeAssert.equal(first.runs()[1].status, "starting", "the crash came too late");
    await crash();
    await connectAgain();
    for (const thread of threads.slice(0, 2)) {
      const runs = await thread.finished(2);
      NodeAssert.equal(runs.length, 2);
      NodeAssert.equal(runs[1].status, "completed");
      NodeAssert.equal(runs[1].restartContinuationOfRunId, runs[0].id);
    }
    // The second crash counts, or a message that ends the server would be sent for ever.
    const { attempt_count: attempts } = db
      .prepare(
        `SELECT attempt_count FROM orchestration_v2_effect_outbox
         WHERE effect_type = 'provider-turn.start' AND json_extract(payload_json, '$.runId') = ?`,
      )
      .get(first.runs()[1].id);
    NodeAssert.equal(attempts, 2);
    // Its project does not want that.
    NodeAssert.deepEqual(
      threads[2].runs().map((run) => run.status),
      ["cancelled"],
    );
  },
};

let failed = 0;
const attempt = async (name, check) => {
  try {
    await check();
    console.log("ok     ", name);
  } catch (error) {
    failed += 1;
    console.log("FAILED ", name, error.stack.split("\n").slice(0, 12).join("\n        "));
  }
};
try {
  cookie = await signIn();
  client = await connect(port, cookie);
  db = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"), {
    readOnly: true,
    timeout: 5000,
  });
  scratch = (await client.call("projects.ensureScratch", {})).projectId;
  const wanted = process.argv.slice(2);
  const chosen = (from) =>
    Object.entries(from).filter(([name]) => !wanted.length || wanted.includes(name));
  await Promise.all(chosen(checks).map(([name, check]) => attempt(name, check)));
  for (const [name, check] of chosen(alone))
    await attempt(name, () =>
      check(async () => {
        client = await until("the server", () => connect(port, cookie).catch(() => undefined));
      }),
    );
  client.close();
} catch (error) {
  failed += 1;
  console.log("FAILED ", error.message, said.slice(-1500));
} finally {
  server.kill();
  await ended;
}
if (failed) console.log(said.slice(-1500), `\nThe folder stays: ${work}`);
else NodeFS.rmSync(work, { recursive: true, force: true });
process.exitCode = failed ? 1 : 0;
