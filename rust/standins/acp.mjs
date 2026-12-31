#!/usr/bin/env node
// Any agent that speaks the Agent Client Protocol. `login` shows a page and a code, and is done after a moment.
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import { log, sleep } from "./script.mjs";

const args = process.argv.slice(2);
const name = NodePath.basename(process.argv[1]).replace(/\.mjs$/, "");
log("start", { args, name, cwd: process.cwd() });
if (args.includes("--version")) {
  console.log("1.4.2");
  process.exit(0);
}
const mark = NodePath.join(process.env.STANDIN_HOME || NodeOS.homedir(), `.standin-${name}`);
if (args[0] === "login") {
  console.log("First copy your one-time code: ABCD-1234");
  console.log("Open https://example.com/device in your browser");
  await sleep(Number(process.env.STANDIN_LOGIN || 6000));
  NodeFS.writeFileSync(mark, "");
  console.log("Signed in.");
  process.exit(0);
}
if (args[0] === "logout") {
  NodeFS.rmSync(mark, { force: true });
  process.exit(0);
}

const send = (message) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
const waiting = new Map();
let asked = 1000;
const ask = (method, params) =>
  new Promise((done) => {
    asked += 1;
    waiting.set(asked, done);
    send({ id: asked, method, params });
  });
const chosen = { model: "standin-large", mode: "ask", thought: "medium" };
const option = (id, title, category, all) => ({
  id,
  name: title,
  category,
  type: "select",
  currentValue: chosen[id],
  options: all.map(([value, words]) => ({ value, name: words })),
});
const options = () => [
  option("model", "Model", "model", [
    ["standin-large", "Stand-in Large"],
    ["standin-small", "Stand-in Small"],
  ]),
  option("mode", "Mode", "mode", [
    ["ask", "Ask"],
    ["plan", "Plan"],
  ]),
  option("thought", "Thinking", "thought_level", [
    ["low", "Low"],
    ["medium", "Medium"],
    ["high", "High"],
  ]),
];
let stopped = false;

async function turn(sessionId, prompt) {
  const update = (update) => send({ method: "session/update", params: { sessionId, update } });
  const words = (text) => ({ type: "text", text });
  const text = prompt.map((part) => part.text ?? "").join("\n");
  stopped = false;
  update({ sessionUpdate: "agent_thought_chunk", content: words("Looking at what is asked.") });
  update({
    sessionUpdate: "plan",
    entries: [
      { content: "Look around", priority: "medium", status: "completed" },
      { content: "Write the file", priority: "medium", status: "in_progress" },
    ],
  });
  await sleep(400);
  const file = NodePath.join(process.cwd(), "from-agent.txt");
  const call = {
    toolCallId: `call-${asked}`,
    title: "Write from-agent.txt",
    kind: "edit",
    locations: [{ path: file }],
    content: [{ type: "diff", path: file, oldText: null, newText: "Hello\n" }],
  };
  update({ sessionUpdate: "tool_call", status: "pending", ...call });
  const answer = await ask("session/request_permission", {
    sessionId,
    toolCall: call,
    options: [
      { optionId: "yes", name: "Allow", kind: "allow_once" },
      { optionId: "no", name: "Reject", kind: "reject_once" },
    ],
  });
  const allowed = answer.result?.outcome?.optionId === "yes";
  if (allowed) NodeFS.writeFileSync(file, "Hello\n");
  update({
    sessionUpdate: "tool_call_update",
    toolCallId: call.toolCallId,
    status: allowed ? "completed" : "failed",
  });
  for (const piece of `You said **${text.trim().split("\n").at(-1)}**. ${allowed ? "The file is written." : "Nothing was written."}`.split(/(?<= )/)) {
    if (stopped) return "cancelled";
    update({ sessionUpdate: "agent_message_chunk", content: words(piece) });
    await sleep(30);
  }
  return "end_turn";
}

async function hear(message) {
  const { id, method, params } = message;
  if (!method) {
    waiting.get(id)?.(message);
    return waiting.delete(id);
  }
  log("heard", { method });
  const answer = (result) => send({ id, result });
  const session = () => {
    if (!NodeFS.existsSync(mark))
      return send({ id, error: { code: -32000, message: "Authentication required" } });
    const sessionId = params.sessionId ?? `standin-${Date.now()}`;
    answer({ sessionId, configOptions: options() });
    const availableCommands = [{ name: "review", description: "Look at the changes" }];
    const update = { sessionUpdate: "available_commands_update", availableCommands };
    send({ method: "session/update", params: { sessionId, update } });
  };
  switch (method) {
    case "initialize":
      return answer({
        protocolVersion: 1,
        agentCapabilities: { loadSession: false, sessionCapabilities: { resume: {} } },
        agentInfo: { name, version: "1.4.2" },
        authMethods: [],
      });
    case "session/new":
    case "session/resume":
      return session();
    case "session/set_config_option":
      chosen[params.configId] = params.value;
      return answer({ configOptions: options() });
    case "session/prompt":
      return answer({ stopReason: await turn(params.sessionId, params.prompt) });
    case "session/cancel":
      stopped = true;
      return undefined;
    default:
      return id === undefined ? undefined : send({ id, error: { code: -32601, message: "Not known" } });
  }
}

let rest = "";
process.stdin.on("data", (chunk) => {
  const all = (rest + chunk).split("\n");
  rest = all.pop();
  for (const line of all) if (line.trim()) void hear(JSON.parse(line));
});
process.stdin.on("end", () => process.exit(0));
