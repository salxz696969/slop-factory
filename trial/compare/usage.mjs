// Asks both servers what the same made-up transcripts used, and prints where the answers differ.
//   trial/compare/sandbox.sh node trial/compare/usage.mjs
import * as NodeAssert from "node:assert/strict";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeZlib from "node:zlib";
import { connect } from "../../rust/standins/client.mjs";
import { cookieOf, folders, root, SIDES, startServer, stop } from "./stage.mjs";

const homes = NodePath.join(root, "usage-homes");
const lines = (file, entries, end = "\n") => {
  const path = NodePath.join(homes, file);
  NodeFS.mkdirSync(NodePath.dirname(path), { recursive: true });
  NodeFS.writeFileSync(
    path,
    entries.map((one) => (typeof one === "string" ? one : JSON.stringify(one))).join("\n") + end,
  );
  return path;
};
const now = Date.now();
const at = (hours, ms = 0) => new Date(now - hours * 3_600_000 + ms).toISOString();

const claude = (id, hours, usage, more = {}) => ({
  type: "assistant",
  timestamp: at(hours),
  requestId: `req_${id}`,
  sessionId: more.session ?? "s1",
  ...(more.cost === undefined ? {} : { costUSD: more.cost }),
  message: { id: `msg_${id}`, model: more.model ?? "claude-opus-5-6", usage, content: '"usage"' },
});
const tokens = (input, cached, written, output, more = {}) => ({
  input_tokens: input,
  cache_read_input_tokens: cached,
  cache_creation_input_tokens: written,
  output_tokens: output,
  ...more,
});
const meta = (id, hours, more = {}) => ({
  type: "session_meta",
  timestamp: at(hours),
  payload: { id, model_provider: "openai", ...more },
});
const turn = (model, id = "t1") => ({
  type: "turn_context",
  payload: { model, turn_id: id },
});
const speed = (service_tier) => ({
  type: "event_msg",
  payload: { type: "thread_settings_applied", thread_settings: { service_tier } },
});
const used = (input, cached, output, reasoning = 0) => ({
  input_tokens: input,
  cached_input_tokens: cached,
  output_tokens: output,
  reasoning_output_tokens: reasoning,
  total_tokens: input + output,
});
const plus = (a, b) => Object.fromEntries(Object.keys(a).map((key) => [key, a[key] + b[key]]));
const count = (hours, last, total, ms = 0) => ({
  type: "event_msg",
  timestamp: at(hours, ms),
  payload: { type: "token_count", info: { last_token_usage: last, total_token_usage: total } },
});
const request = (hours, usage, response_id) => ({
  type: "token_usage_record",
  timestamp: at(hours),
  payload: { usage, ...(response_id ? { response_id } : {}) },
});

function makeTranscripts() {
  NodeFS.rmSync(homes, { recursive: true, force: true });
  const early = claude("1", 30, tokens(5, 1000, 2000, 3));
  lines("claude/projects/shop/a.jsonl", [
    { type: "user", message: 'the word "usage" in a message' },
    early,
    claude("1", 30, tokens(5, 1000, 2000, 700, { output_tokens_details: { thinking_tokens: 90 } })),
    claude(
      "2",
      29,
      tokens(3, 250_000, 100, 50, { cache_creation: { ephemeral_1h_input_tokens: 60 } }),
    ),
    claude("3", 28, tokens(10, 0, 0, 5), { cost: 0.5 }),
    claude("4", 27, tokens(10, 5, 0, 5, { speed: "fast" })),
    claude("5", 26, tokens(1, 1, 1, 1), { model: "<synthetic>" }),
    claude(
      "6",
      3,
      tokens(7, 8, 9, 10, {
        iterations: [
          { type: "message" },
          { type: "advisor_message", model: "claude-sonnet-5-6", ...tokens(100, 0, 0, 200) },
        ],
      }),
      { model: "claude-haiku-5-5[1m]" },
    ),
    '{ broken "usage"',
    { ...claude("7", 2, tokens(1, 2, 3, 4)), timestamp: "no time" },
    claude("8", 24 * 60, tokens(1000, 2, 3, 4), { session: "old" }),
  ]);
  // A conversation that went on in a copy, and a last line without an end.
  lines(
    "claude/projects/shop/b.jsonl",
    [early, claude("9", 1, tokens(11, 12, 13, 14), { session: "s2", model: "nobody-sells-this" })],
    "",
  );
  lines("claude/projects/other/agents/c.jsonl", [
    claude("10", 0.5, tokens(1, 1, 1, 1), { session: "s3", model: "claude_x.1" }),
    claude("11", 0.5, tokens(1, 1, 1, 1), { session: "s3", model: "Claude-B" }),
  ]);
  const old = lines("claude/projects/shop/old.jsonl", [claude("12", 1, tokens(9999, 1, 1, 1))]);
  NodeFS.utimesSync(old, new Date(now - 200 * 86_400_000), new Date(now - 200 * 86_400_000));
  // Behind a link, and a link to itself.
  lines("elsewhere/d.jsonl", [claude("13", 5, tokens(2, 2, 2, 2), { session: "s4" })]);
  NodeFS.symlinkSync(
    NodePath.join(homes, "elsewhere"),
    NodePath.join(homes, "claude/projects/link"),
  );
  NodeFS.symlinkSync(
    NodePath.join(homes, "claude/projects"),
    NodePath.join(homes, "claude/projects/shop/loop"),
  );

  const one = used(1000, 200, 50, 10);
  const two = used(3000, 900, 80, 20);
  const big = used(300_000, 1000, 80, 20);
  const both = plus(one, two);
  const three = plus(both, big);
  lines("codex/sessions/2026/a.jsonl", [
    meta("c1", 20),
    turn("gpt-6-sol"),
    count(20, one, one),
    count(19.9, one, one),
    speed("priority"),
    count(19, two, both),
    speed("ultrafast"),
    count(18, big, three),
    speed("default"),
    turn("gpt-6-luna", "t2"),
    count(17, used(0, 0, 0), three),
    count(16, two, plus(three, two)),
    // A jump that nothing explains, one that a record explains, and a program that starts over.
    count(15, one, plus(plus(three, both), both)),
    request(14.6, two),
    request(14.5, one),
    count(14, one, plus(plus(three, both), plus(both, both))),
    count(13, one, one),
    count(13, one, one),
    count(12, two, plus(one, two)),
    count(11, one, used(5, 0, 2)),
    {
      type: "event_msg",
      timestamp: at(10),
      payload: {
        type: "token_count",
        info: { last_token_usage: { input_tokens: 5, cached_input_tokens: 9, output_tokens: 1 } },
      },
    },
    { type: "event_msg", timestamp: at(9), payload: { type: "token_count", info: null } },
  ]);
  lines("codex/sessions/2026/b.jsonl", [
    meta("c2", 8, { source: { subagent: { thread_spawn: { parent_thread_id: "c1" } } } }),
    turn("gpt-6-sol", "t9"),
    { ...count(8, one, one, 20) },
    { ...count(8, two, both, 40) },
    count(7.9, one, plus(both, one)),
    request(7, one, "r1"),
    request(7, one, "r1"),
    request(6, two, "r2"),
    count(6, two, both),
    turn("gpt-6-luna", "t10"),
    count(5, one, plus(both, one)),
  ]);
  // Moved while it was read, so it is there twice.
  const moved = [meta("c3", 4), turn("gpt-6-sol"), count(4, one, one), count(3.9, two, both)];
  lines("codex/sessions/2026/c.jsonl", moved);
  lines("codex/archived_sessions/c.jsonl", moved);
  lines("codex/sessions/2026/d.jsonl", [
    meta("c4", 4),
    turn("gpt-6-sol"),
    {
      type: "event_msg",
      timestamp: at(4),
      payload: { type: "token_count", info: { last_token_usage: one } },
    },
    {
      type: "event_msg",
      timestamp: at(3),
      payload: { type: "token_count", info: { last_token_usage: one } },
    },
    {
      type: "event_msg",
      timestamp: at(2),
      payload: { type: "token_count", info: { last_token_usage: two } },
    },
  ]);
  // Put away by Codex, in two parts. The second one was cut off.
  const packed = [meta("c5", 3), turn("gpt-6-sol"), count(3, one, one), count(2, two, both)];
  const parts = [packed.slice(0, 3), packed.slice(3)].map((part) =>
    NodeZlib.zstdCompressSync(part.map((line) => `${JSON.stringify(line)}\n`).join("")),
  );
  const archive = NodePath.join(homes, "codex/archived_sessions/e.jsonl.zst");
  NodeFS.writeFileSync(archive, Buffer.concat(parts));
  NodeFS.writeFileSync(archive.replace("/e.", "/f."), Buffer.concat(parts).subarray(0, -9));
  // Nobody allowed these.
  lines("private/projects/shop/a.jsonl", [claude("99", 1, tokens(1e6, 0, 0, 1e6))]);
  lines("private/sessions/a.jsonl", [meta("c9", 4), turn("gpt-6-sol"), count(4, one, one)]);
}

const M = 1e-6;
const price = (input, output, more = {}) => ({
  input_cost_per_token: input * M,
  output_cost_per_token: output * M,
  ...more,
});
const list = {
  sample_spec: { note: 1 },
  "claude-opus-5-6": price(5, 25, {
    cache_read_input_token_cost: 0.5 * M,
    cache_creation_input_token_cost: 6.25 * M,
    cache_creation_input_token_cost_above_1hr: 10 * M,
    input_cost_per_token_above_200k_tokens: 10 * M,
    output_cost_per_token_above_200k_tokens: 37.5 * M,
    provider_specific_entry: { fast: 6 },
  }),
  "anthropic.claude-sonnet-5-6": price(3, 15),
  "claude-haiku-5-5": { alias_of: "vertex/claude-haiku-5-5@1" },
  "vertex/claude-haiku-5-5@1": price(1, 5, { cache_read_input_token_cost: 0.1 * M }),
  "openai/gpt-6-sol": price(2, 10, {
    cache_read_input_token_cost: 0.2 * M,
    input_cost_per_token_priority: 4 * M,
    output_cost_per_token_priority: 20 * M,
    input_cost_per_token_ultrafast: 8 * M,
    output_cost_per_token_ultrafast: 40 * M,
    input_cost_per_token_above_272k_tokens: 3 * M,
    input_cost_per_token_above_272k_tokens_priority: 6 * M,
    output_cost_per_token_above_272k_tokens_priority: 30 * M,
  }),
  "azure/gpt-6-sol": price(9, 9),
  "azure/gpt-6-luna": price(0.5, 2),
  "other/gpt-6-luna": price(0.5, 2, { cache_read_input_token_cost: 0.5 * M }),
  "reseller/x-1": price(7, 7),
  "openai/x-1": { alias_of: "azure/gpt-6-luna" },
  "a/clash": price(1, 1),
  "b/clash": price(2, 2),
};

function makeData(side, settings) {
  const { home, data } = folders(side);
  NodeFS.rmSync(home, { recursive: true, force: true });
  NodeFS.mkdirSync(data, { recursive: true });
  NodeFS.writeFileSync(NodePath.join(data, "settings.json"), JSON.stringify(settings));
  // In the future, so that nobody looks for a newer list.
  NodeFS.writeFileSync(
    NodePath.join(data, "usage-model-rates.json"),
    JSON.stringify({ fetchedAtMs: now + 60_000, document: list }),
  );
}
const account = (driver, home, more = {}) => ({
  driver,
  enabled: true,
  usageAccess: "allowed",
  ...more,
  config: { binaryPath: "/bin/false", homePath: NodePath.join(homes, home) },
});
const settings = {
  providerInstances: {
    claudeAgent: account("claudeAgent", "claude"),
    codex: account("codex", "codex"),
    // The same folder again, one that is not there, one without an answer, one with a no.
    twice: account("codex", "codex"),
    gone: account("claudeAgent", "nowhere"),
    unasked: account("claudeAgent", "private", { usageAccess: undefined }),
    unasked2: account("codex", "private", { usageAccess: undefined }),
    denied: account("codex", "private", { usageAccess: "denied" }),
    off: account("codex", "private", { usageAccess: undefined, enabled: false }),
  },
  usageModelAliases: { "gpt-6-luna": "mine", mine: "gpt-6-sol", loop: "loop2", loop2: "loop" },
  usagePriceOverrides: {
    "claude-sonnet-5-6": { inputCostPerMillionTokens: 1, outputCostPerMillionTokens: 2 },
  },
};

const day = (days) => at(24 * days).slice(0, 10);
const questions = {
  week: { sinceDay: day(6), untilDay: day(0), timeZone: "UTC" },
  "half a year elsewhere": { sinceDay: day(180), untilDay: day(0), timeZone: "Asia/Kathmandu" },
  yesterday: { sinceDay: day(1), untilDay: day(1), timeZone: "America/New_York" },
  hours: {
    sinceDay: day(1),
    untilDay: day(0),
    timeZone: "UTC",
    resolution: "hour",
    sinceTime: at(24),
    untilTime: at(0),
  },
  "one model": {
    sinceDay: day(6),
    untilDay: day(0),
    timeZone: "UTC",
    modelFilter: {
      exclude: [{ model: "gpt-6-sol" }, { model: "claude-opus-5-6", provider: "claude" }],
    },
  },
  "wrong days": { sinceDay: day(0), untilDay: day(6), timeZone: "UTC" },
  "wrong hours": { sinceDay: day(6), untilDay: day(0), timeZone: "UTC", resolution: "hour" },
};
/** Without times and places, and with dollars as people see them. */
const plain = (value, side) =>
  JSON.parse(JSON.stringify(value).replaceAll(folders(side).home, "HOME"), (key, one) =>
    ["readAt", "scanDurationMs", "revision"].includes(key)
      ? undefined
      : typeof one === "number"
        ? Number(one.toPrecision(9))
        : one,
  );

let wrong = 0;
const servers = [];
try {
  makeTranscripts();
  const windows = {};
  const begin = async (side) => {
    const server = await startServer(side);
    servers.push(server);
    windows[side] = await connect(SIDES[side].server, await cookieOf(side, server.code));
    return server;
  };
  for (const side of ["ts", "rs"]) makeData(side, settings);
  let running = await Promise.all(["ts", "rs"].map(begin));
  const ask = async (when) => {
    for (const [name, question] of Object.entries(questions)) {
      const [ts, rs] = await Promise.all(
        ["ts", "rs"].map((side) =>
          windows[side]
            .call("server.getUsageSummary", question)
            .catch((error) => JSON.parse(error.message)[0]?.error ?? error.message)
            .then((answer) => {
              const { cause: _cause, message: _message, ...rest } = answer;
              return plain(rest, side);
            }),
        ),
      );
      try {
        NodeAssert.deepEqual(rs, ts);
        console.log(`same: ${when}, ${name} (${ts.buckets?.length ?? ts.detail} parts)`);
      } catch (error) {
        wrong++;
        console.log(`DIFFERENT: ${when}, ${name}\n${error.message}`);
      }
    }
  };
  await ask("first");
  // More in a file, and files that are gone. They still count, also after a restart.
  NodeFS.appendFileSync(
    NodePath.join(homes, "claude/projects/shop/b.jsonl"),
    `\n${JSON.stringify(claude("20", 0.2, tokens(100, 200, 300, 400), { session: "s2" }))}\n`,
  );
  NodeFS.rmSync(NodePath.join(homes, "claude/projects/shop/a.jsonl"));
  NodeFS.rmSync(NodePath.join(homes, "codex/sessions"), { recursive: true });
  await ask("deleted");
  await Promise.all(running.map((server) => stop(server)));
  running = await Promise.all(["ts", "rs"].map(begin));
  await ask("restarted");
  // Each reads what the other one kept.
  await Promise.all(running.map((server) => stop(server)));
  const kept = (side) => NodePath.join(folders(side).data, "usage-scan-cache-v22.json");
  for (const side of ["ts", "rs"]) NodeFS.rmSync(`${kept(side)}.changes`, { force: true });
  const mine = NodeFS.readFileSync(kept("rs"));
  NodeFS.copyFileSync(kept("ts"), kept("rs"));
  NodeFS.writeFileSync(kept("ts"), mine);
  NodeFS.rmSync(NodePath.join(folders("ts").data, "usage-summary-cache-v1.json"), { force: true });
  await Promise.all(["ts", "rs"].map(begin));
  await ask("changed places");
} finally {
  await Promise.all(servers.map((server) => stop(server)));
}
console.log(wrong ? `${wrong} different` : "all the same");
process.exit(wrong ? 1 : 0);
