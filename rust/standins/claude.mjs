#!/usr/bin/env node
// Speaks the streaming JSON of `claude`, as the recorded transcripts in apps/server/testkit show it.
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import { choose, lines, log, markdown, sleep, title, words } from "./script.mjs";

const args = process.argv.slice(2);
let signedIntoNotes = false;
const began = Date.now();
/** What `mcp_status` says. A key in it must not reach a window. */
const connectors = () => {
  const late = Date.now() - began > 400;
  const config = { type: "http", url: "https://notes.example.com/mcp?key=top-secret" };
  const notes = signedIntoNotes ? "connected" : "needs-auth";
  const all = [
    { name: "notes", status: notes, scope: "local", urlHost: "notes.example.com", config },
    { name: "slop-factory", status: "connected", scope: "dynamic" },
  ];
  const tools = [{ name: "search" }, { name: "read" }];
  if (late) all.push({ name: "claude.ai Drawings", status: "connected", scope: "claudeai", tools });
  return all;
};
log("start", { args, cwd: process.cwd(), env: Object.keys(process.env).sort() });
const option = (name) => {
  const index = args.findIndex((arg) => arg === name || arg.startsWith(`${name}=`));
  return index === -1
    ? undefined
    : args[index] === name
      ? args[index + 1]
      : args[index].slice(name.length + 1);
};
if (args.includes("--version")) {
  console.log("2.1.301 (Claude Code)");
  process.exit(0);
}
const email = process.env.STANDIN_EMAIL ?? "standin@example.com";
// Signed in until a sign-out in a home of its own.
const home = process.env.CLAUDE_CONFIG_DIR || NodePath.join(NodeOS.homedir(), ".claude");
const signedOut = NodePath.join(home, "standin-signed-out");
if (args[0] === "auth" && args[1] === "logout") {
  if (process.env.CLAUDE_CONFIG_DIR) NodeFS.writeFileSync(signedOut, "");
  process.exit(0);
}
if (args[0] === "auth" && args[1] === "login") {
  // The code "good" signs in. A helper for the browser gets a page that comes back by itself.
  const page = (to) =>
    `https://claude.ai/oauth/authorize?code=true&redirect_uri=${encodeURIComponent(to)}&state=x`;
  console.log("Opening browser to sign in…");
  console.log(
    `If the browser didn't open, visit: ${page("https://platform.claude.com/oauth/code/callback")}`,
  );
  if (process.env.BROWSER && process.env.BROWSER !== "true")
    NodeChildProcess.execFileSync(process.env.BROWSER, [page("http://localhost:54545/callback")]);
  process.stdin.once("data", (code) => {
    if (code.toString().trim() !== "good") process.exit(1);
    NodeFS.rmSync(signedOut, { force: true });
    process.exit(0);
  });
  await new Promise(() => {});
}
if (args[0] === "auth") {
  const loggedIn = !NodeFS.existsSync(signedOut);
  console.log(
    JSON.stringify(
      loggedIn
        ? {
            loggedIn,
            authMethod: "claude.ai",
            subscriptionType: "max",
            email,
          }
        : { loggedIn },
    ),
  );
  process.exit(0);
}

if (args.includes("-p")) {
  const made = await title(NodeFS.readFileSync(0, "utf8"));
  if (made === undefined) {
    console.error("The stand-in makes no title.");
    process.exit(1);
  }
  console.log(JSON.stringify({ type: "result", structured_output: made }));
  process.exit(0);
}

const resumed = option("--resume");
const session =
  (args.includes("--fork-session") ? undefined : resumed) ??
  option("--session-id") ??
  NodeCrypto.randomUUID();
// STANDIN_MEMORY: like the real program it keeps each conversation in a file, copies one on demand,
// and refuses to go on with one that has no file.
const folder = NodePath.join(home, "projects", process.cwd().replaceAll(/[^A-Za-z0-9]/g, "-"));
const file = (id) => NodePath.join(folder, `${id}.jsonl`);
let memory = [];
function remember(entry) {
  if (!process.env.STANDIN_MEMORY) return;
  const parentUuid = memory.at(-1)?.uuid ?? null;
  const line = {
    parentUuid,
    isSidechain: false,
    cwd: process.cwd(),
    sessionId: session,
    timestamp: new Date().toISOString(),
    ...entry,
  };
  memory.push(line);
  NodeFS.mkdirSync(folder, { recursive: true });
  NodeFS.appendFileSync(file(session), `${JSON.stringify(line)}\n`);
}
function refuse(reason) {
  console.log(
    JSON.stringify({
      type: "result",
      subtype: "error_during_execution",
      is_error: true,
      duration_ms: 0,
      num_turns: 0,
      session_id: resumed,
      errors: [reason],
    }),
  );
  console.error(reason);
  process.exit(1);
}
if (process.env.STANDIN_MEMORY && resumed) {
  if (!NodeFS.existsSync(file(resumed)))
    refuse(`No conversation found with session ID: ${resumed}`);
  memory = NodeFS.readFileSync(file(resumed), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter((line) => line.type === "user" || line.type === "assistant");
  // After going back the file holds both ways, and the newest one counts.
  const known = new Map(memory.map((line) => [line.uuid, line]));
  const all = memory;
  memory = [];
  for (let line = all.at(-1); line; line = known.get(line.parentUuid)) memory.unshift(line);
  const until = option("--resume-session-at");
  if (until) {
    if (!known.has(until)) refuse(`No message found with message.uuid of: ${until}`);
    memory = [];
    for (let line = known.get(until); line; line = known.get(line.parentUuid)) memory.unshift(line);
  }
  if (session !== resumed) {
    const copied = memory;
    memory = [];
    for (const { parentUuid: _, sessionId: __, ...entry } of copied) remember(entry);
  }
}
let model = option("--model") ?? "claude-sonnet-5-6";
let mode = option("--permission-mode") ?? "default";
const partial = args.includes("--include-partial-messages");
const send = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
const event = (message) => {
  const uuid = NodeCrypto.randomUUID();
  if (message.type === "assistant") remember({ type: "assistant", uuid, message: message.message });
  send({ ...message, uuid, session_id: session });
};
// STANDIN_LIVE: each answer uses one percent more of the plan. "tells" says so after each answer as a newer Claude
// does, "asked" only when it is asked, and "refuses" tells it but answers a question with an error while it works.
const live = process.env.STANDIN_LIVE;
let answers = 0;
const plan = () => ({
  five_hour: {
    utilization: Number(process.env.STANDIN_USED ?? 0.415) * 100 + answers,
    resets_at: "2030-01-01T03:00:00.123456+00:00",
  },
  seven_day: { utilization: 12 + answers, resets_at: "2030-01-05T03:00:00Z" },
  seven_day_opus: { utilization: 99, resets_at: null },
  model_scoped: [
    { display_name: "Fable 5 (big)", utilization: 77, resets_at: null },
    { display_name: "Unknown", utilization: null, resets_at: null },
  ],
  extra_usage: { is_enabled: true, monthly_limit: 5000, used_credits: 1234, utilization: 1 },
});
/** What a newer Claude says of its own accord: all limits as shares, and no share at the top. */
function tellLimits() {
  const { five_hour, seven_day } = plan();
  const told = ({ utilization, resets_at }) => ({
    status: "allowed",
    utilization: utilization / 100,
    resetsAt: Math.floor(Date.parse(resets_at) / 1000),
  });
  event({
    type: "rate_limit_event",
    rate_limit_info: {
      status: "allowed",
      rateLimitType: "five_hour",
      resetsAt: told(five_hour).resetsAt,
      unifiedWindows: { five_hour: told(five_hour), seven_day: told(seven_day) },
    },
  });
}
const usage = {
  input_tokens: 3,
  cache_creation_input_tokens: 200,
  cache_read_input_tokens: 9000,
  output_tokens: 20,
  service_tier: "standard",
};
const modelUsage = () => ({
  [model]: {
    inputTokens: 3,
    outputTokens: 20,
    cacheReadInputTokens: 9000,
    cacheCreationInputTokens: 200,
    webSearchRequests: 0,
    costUSD: 0.01,
    contextWindow: 200000,
    maxOutputTokens: 32000,
  },
});

const waiting = new Map();
function ask(request) {
  const request_id = NodeCrypto.randomUUID();
  send({ type: "control_request", request_id, request });
  return new Promise((resolve) => waiting.set(request_id, resolve));
}

/** One assistant message: its blocks as they stream, then each block whole. */
async function say(blocks, wait = 15) {
  const id = `msg_${NodeCrypto.randomUUID().replaceAll("-", "").slice(0, 24)}`;
  const base = {
    model,
    id,
    type: "message",
    role: "assistant",
    stop_reason: null,
    stop_sequence: null,
    usage,
  };
  const stream = (value) =>
    partial && event({ type: "stream_event", event: value, parent_tool_use_id: null });
  stream({ type: "message_start", message: { ...base, content: [] } });
  for (const [index, block] of blocks.entries()) {
    const empty = {
      text: { text: "" },
      thinking: { thinking: "", signature: "" },
      tool_use: { input: {} },
    };
    stream({
      type: "content_block_start",
      index,
      content_block: { ...block, ...empty[block.type] },
    });
    const text = block.text ?? block.thinking;
    const pieces = block.pieces ?? (text ?? JSON.stringify(block.input)).match(/\S+\s*|\s+/g) ?? [];
    for (const piece of pieces) {
      if (stopped) return;
      const delta = {
        text: { type: "text_delta", text: piece },
        thinking: { type: "thinking_delta", thinking: piece },
        tool_use: { type: "input_json_delta", partial_json: piece },
      }[block.type];
      stream({ type: "content_block_delta", index, delta });
      if (wait) await sleep(wait);
    }
    const { pieces: _, ...whole } = block;
    if (stopped) return;
    if (live) answers += 1;
    event({ type: "assistant", message: { ...base, content: [whole] }, parent_tool_use_id: null });
    if (live === "tells" || live === "refuses") tellLimits();
    stream({ type: "content_block_stop", index });
  }
  const stop_reason = blocks.at(-1).type === "tool_use" ? "tool_use" : "end_turn";
  stream({ type: "message_delta", delta: { stop_reason, stop_sequence: null }, usage });
  stream({ type: "message_stop" });
}

const toolUse = (name, input) => ({
  type: "tool_use",
  id: `toolu_${NodeCrypto.randomUUID().replaceAll("-", "").slice(0, 24)}`,
  name,
  input,
});
const toolResult = (id, content, extra, is_error = false) =>
  event({
    type: "user",
    message: {
      role: "user",
      content: [{ tool_use_id: id, type: "tool_result", content, is_error }],
    },
    parent_tool_use_id: null,
    timestamp: new Date().toISOString(),
    tool_use_result: extra ?? content,
  });

async function run(name, input, work, held) {
  const tool = toolUse(name, input);
  await say([tool], 5);
  if (stopped) return;
  const free = mode === "bypassPermissions" || (mode === "acceptEdits" && name !== "Bash");
  // `held` is what a rule or a safety check of Claude says about it, also with full access.
  if (name === "AskUserQuestion" || !free || held) {
    const answer = await ask({
      subtype: "can_use_tool",
      tool_name: name,
      input,
      tool_use_id: tool.id,
      permission_suggestions:
        name === "Bash"
          ? [
              {
                type: "addRules",
                rules: [{ toolName: "Bash", ruleContent: input.command }],
                behavior: "allow",
                destination: "session",
              },
            ]
          : [],
      ...(name === "Bash" ? { description: input.description } : {}),
      ...held,
    });
    log("permission", answer);
    if (stopped) return;
    if (answer.behavior !== "allow") {
      toolResult(tool.id, answer.message ?? "Denied", `Error: ${answer.message}`, true);
      return "denied";
    }
    input = answer.updatedInput ?? input;
  }
  await sleep(120);
  if (stopped) return;
  const [content, extra] = work(input, tool.id);
  toolResult(tool.id, content, extra);
  return content;
}
const bash = (command, output, held) =>
  run(
    "Bash",
    { command, description: "Run a command" },
    () => [
      output,
      { stdout: output, stderr: "", interrupted: false, isImage: false, noOutputExpected: false },
    ],
    held,
  );
const heldBack = (command, held) => async () => {
  const result = await bash(command, "done", held);
  if (stopped) return;
  await say([{ type: "text", text: result === "denied" ? "It was held back." : "It ran." }]);
};

const scenarios = {
  recall: ({ known }) => say([{ type: "text", text: `I know: ${known.join(" | ") || "nothing"}` }]),
  forget: async () => {
    await say([{ type: "text", text: "Forgotten." }]);
    NodeFS.rmSync(file(session), { force: true });
  },
  async tools() {
    await say([
      {
        type: "thinking",
        thinking: "I look at the folder first and then change one file.",
        signature: "standin",
      },
      { type: "text", text: "Let me look at the folder." },
    ]);
    await bash("ls", "README.md\nnotes.txt");
    const file_path = NodePath.join(process.cwd(), "standin.txt");
    await run("Write", { file_path, content: "one\ntwo\n" }, () => {
      const before = NodeFS.existsSync(file_path) ? NodeFS.readFileSync(file_path, "utf8") : null;
      NodeFS.writeFileSync(file_path, "one\ntwo\n");
      return [
        `File created successfully at: ${file_path}`,
        {
          type: before === null ? "create" : "update",
          filePath: file_path,
          content: "one\ntwo\n",
          structuredPatch: [],
          originalFile: before,
        },
      ];
    });
    await say([
      {
        type: "text",
        text: "Done. I listed the folder and wrote **standin.txt**.\n\n- one\n- two\n",
      },
    ]);
  },
  async approve() {
    const result = await bash("npm test", "all tests passed");
    if (stopped) return;
    await say([
      {
        type: "text",
        text: result === "denied" ? "You said no, so I did not run it." : "The tests passed.",
      },
    ]);
  },
  async question() {
    const questions = [
      {
        question: "Which color do you want?",
        header: "Color",
        multiSelect: false,
        options: [
          { label: "Red", description: "Warm" },
          { label: "Blue", description: "Cool" },
        ],
      },
    ];
    let answers;
    const result = await run("AskUserQuestion", { questions }, (input) => {
      answers = input.answers;
      return [
        `User has answered your questions: ${JSON.stringify(answers)}`,
        { questions, answers },
      ];
    });
    if (stopped) return;
    await say([
      {
        type: "text",
        text:
          result === "denied"
            ? "No answer, so I stop here."
            : `You chose ${Object.values(answers ?? {}).join(", ")}.`,
      },
    ]);
  },
  // Leaves a command running for a moment after the turn, and says so as Claude Code 2.1.358 does.
  async background() {
    const list = (tasks) =>
      event({ type: "system", subtype: "background_tasks_changed", tasks });
    const task = { task_id: "b1", task_type: "local_bash", description: "Dev server" };
    await run("Bash", { command: "npm run dev", run_in_background: true }, (_, id) => {
      list([{ ...task, start_time: Date.now() }]);
      event({ type: "system", subtype: "task_started", ...task, tool_use_id: id });
      return ["Command running in background with ID: b1", { backgroundTaskId: "b1" }];
    });
    await say([{ type: "text", text: "It runs." }]);
    setTimeout(() => list([]), 1500);
  },
  async todo() {
    const todos = (a, b) => ({
      todos: [
        { content: "Read the code", status: a, activeForm: "Reading the code" },
        { content: "Fix the bug", status: b, activeForm: "Fixing the bug" },
      ],
    });
    for (const step of [
      todos("in_progress", "pending"),
      todos("completed", "in_progress"),
      todos("completed", "completed"),
    ]) {
      const tool = toolUse("TodoWrite", step);
      await say([tool], 2);
      await sleep(200);
      if (stopped) return;
      toolResult(tool.id, "Todos have been modified successfully.", {
        oldTodos: [],
        newTodos: step.todos,
      });
    }
    await say([{ type: "text", text: "Both steps are done." }]);
  },
  removal: heldBack("rm -rf ~/things", {
    decision_reason: "\u001b[1mDangerous rm\u001b[0m of a home folder",
  }),
  rule: heldBack("git push", {
    decision_reason: "A rule asks about git push",
    matched_ask_rule: { source: "userSettings", tool_name: "Bash", rule_content: "git push:*" },
    suppress_always_allow_rule: true,
  }),
  async lump({ letters }) {
    await bash("ls", "README.md\nnotes.txt");
    if (stopped) return;
    await sleep(700);
    const text = markdown(letters);
    await say([{ type: "text", text, pieces: text.match(/[^]{1,200}/g) }], 0);
  },
  drip: ({ letters }) => {
    const text = markdown(letters);
    return say([{ type: "text", text, pieces: text.match(/[^]{1,9}/g) }], 20);
  },
  spell: ({ file }) => {
    const text = NodeFS.readFileSync(file, "utf8");
    return say([{ type: "text", text, pieces: text.match(/[^]{1,9}/g) }], 30);
  },
  slow: () => say([{ type: "text", text: [...words(40)].join(""), pieces: [...words(40)] }], 250),
  stream: ({ count, wait }) =>
    say([{ type: "text", text: [...words(count)].join(""), pieces: [...words(count)] }], wait),
  async die() {
    await Promise.race([
      say([{ type: "text", text: [...words(40)].join(""), pieces: [...words(40)] }], 100),
      sleep(600),
    ]);
    process.stderr.write("The stand-in ends here, as asked.\n");
    process.exit(1);
  },
};

const queue = [];
let busy = false;
let stopped = false;
/** A message that is read at once: the work before it ends without a result, and the turn goes on. */
let urgent;
const content = (message) =>
  typeof message.content === "string"
    ? message.content
    : message.content.map((part) => part.text ?? `[${part.type}]`).join("\n");

async function turn(message, uuid) {
  const text = content(message);
  const scenario = choose(text.split("\n").at(-1));
  stopped = false;
  const known = memory.filter(({ type }) => type === "user").map((line) => content(line.message));
  remember({ type: "user", uuid: uuid ?? NodeCrypto.randomUUID(), message });
  event({
    type: "system",
    subtype: "init",
    agents: [],
    apiKeySource: "none",
    claude_code_version: "2.1.301",
    cwd: process.cwd(),
    tools: ["Bash", "Read", "Write", "Edit"],
    mcp_servers: [],
    model,
    permissionMode: mode,
    slash_commands: [],
    output_style: "default",
    skills: [],
    plugins: [],
    fast_mode_state: "off",
  });
  const result = {
    type: "result",
    subtype: "success",
    is_error: false,
    duration_ms: 1000,
    duration_api_ms: 900,
    num_turns: 1,
    result: "",
    stop_reason: "end_turn",
    total_cost_usd: 0.01,
    usage,
    modelUsage: modelUsage(),
    permission_denials: [],
    terminal_reason: "completed",
    user_message_uuids: uuid ? [uuid] : [],
  };
  if (scenario.name === "error" || scenario.name === "limit") {
    const reason =
      scenario.name === "error"
        ? "API Error: 500 the stand-in fails, as asked."
        : `Claude AI usage limit reached|${Math.floor(Date.now() / 1000) + 3600}`;
    event({
      type: "assistant",
      parent_tool_use_id: null,
      error: scenario.name === "limit" ? "rate_limit" : "server_error",
      message: {
        model: "<synthetic>",
        id: NodeCrypto.randomUUID(),
        type: "message",
        role: "assistant",
        stop_reason: "stop_sequence",
        stop_sequence: "",
        usage: { ...usage, output_tokens: 0 },
        content: [{ type: "text", text: reason }],
      },
    });
    event({
      ...result,
      is_error: true,
      result: reason,
      terminal_reason: "api_error",
      api_error_status: scenario.name === "error" ? 500 : 429,
    });
    return;
  }
  await (scenarios[scenario.name]?.({ ...scenario, known }) ??
    say([{ type: "text", text: `You said: ${text}` }]));
  if (urgent) {
    event({ type: "command_lifecycle", command_uuid: urgent, state: "started" });
    urgent = undefined;
  } else if (stopped) {
    event({
      type: "user",
      message: { role: "user", content: [{ type: "text", text: "[Request interrupted by user]" }] },
      parent_tool_use_id: null,
    });
    event({
      ...result,
      subtype: "error_during_execution",
      is_error: true,
      stop_reason: null,
      errors: [],
      result: undefined,
      terminal_reason: "aborted_streaming",
    });
  } else {
    if (process.env.STANDIN_PLAN && !live)
      event({
        type: "rate_limit_event",
        rate_limit_info: {
          status: "allowed",
          rateLimitType: "five_hour",
          utilization: Number(process.env.STANDIN_USED ?? 0.5),
          resetsAt: 1893466800,
        },
      });
    event(result);
  }
}
async function work() {
  if (busy) return;
  busy = true;
  while (queue.length) {
    const next = queue.shift();
    await turn(next.message, next.uuid);
  }
  busy = false;
  if (ended) process.exit(0);
}

let ended = false;
lines(
  process.stdin,
  (message) => {
    log("in", message);
    if (message.type === "user") {
      if (args.includes("--replay-user-messages"))
        send({ ...message, session_id: session, isReplay: true });
      if (busy && message.priority === "now") {
        queue.unshift(message);
        [urgent, stopped] = [message.uuid, true];
      } else queue.push(message);
      void work();
    } else if (message.type === "control_response") {
      const { request_id, response } = message.response;
      waiting.get(request_id)?.(response ?? {});
      waiting.delete(request_id);
    } else if (message.type === "control_request") {
      const { subtype } = message.request;
      if (subtype === "interrupt") {
        stopped = true;
        for (const resolve of waiting.values()) resolve({});
        waiting.clear();
      }
      if (subtype === "set_model") model = message.request.model ?? model;
      if (subtype === "set_permission_mode") mode = message.request.mode;
      const place = queue.findIndex((one) => one.uuid === message.request.message_uuid);
      const cancelled = subtype === "cancel_async_message" && place !== -1;
      if (cancelled) queue.splice(place, 1);
      if (subtype === "mcp_authenticate") signedIntoNotes = true;
      const replies = {
        cancel_async_message: { cancelled },
        initialize: {
          commands: [],
          agents: [],
          output_style: "default",
          available_output_styles: ["default"],
          models: [
            { value: "default", displayName: "Default (recommended)", description: "Sonnet 5.6" },
            { value: "opus", displayName: "Opus", description: "Opus 5.6" },
          ],
          account: NodeFS.existsSync(signedOut)
            ? { tokenSource: "none" }
            : { email, subscriptionType: "Claude Max" },
          pid: process.pid,
        },
        set_permission_mode: { mode },
        // STANDIN_PLAN: an account with limits. Without it, one that has none.
        get_usage: process.env.STANDIN_PLAN
          ? { rate_limits_available: true, rate_limits: plan() }
          : { rate_limits_available: false, rate_limits: null },
        // Connectors come a moment later than the rest, and one needs a sign-in until its page was opened.
        mcp_status: { mcpServers: connectors() },
        mcp_authenticate: { authUrl: "https://example.com/sign-in", requiresUserAction: true },
        mcp_set_servers: {
          added: Object.keys(message.request.servers ?? {}),
          removed: [],
          errors: {},
        },
      };
      if (subtype === "get_usage" && live === "refuses" && answers) {
        const { request_id } = message;
        const error = "The stand-in does not say it, as asked.";
        send({ type: "control_response", response: { subtype: "error", request_id, error } });
        return;
      }
      send({
        type: "control_response",
        response: {
          subtype: "success",
          request_id: message.request_id,
          response: replies[subtype] ?? {},
        },
      });
    }
  },
  () => {
    ended = true;
    if (!busy) process.exit(0);
  },
);
