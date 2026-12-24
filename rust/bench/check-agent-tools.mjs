// Compares the tools for agents on both servers.
//   node bench/check-agent-tools.mjs <input of a stand-in agent> <copy of the data> <thread> <account>
import * as NodeChildProcess from "node:child_process";
import * as NodePath from "node:path";
import * as NodeReadline from "node:readline";
import { keyFrom, open, post } from "./agent-tools.mjs";
import { differences } from "./ask.mjs";

const [input, data, thread, account] = process.argv.slice(2);
const port = process.env.RUST_PORT ?? "16790";
const child = NodeChildProcess.spawn(
  "cargo",
  ["test", "serves_an_agent", "--", "--ignored", "--nocapture"],
  {
    cwd: NodePath.resolve(import.meta.dirname, ".."),
    env: {
      ...process.env,
      TRIAL_DATA: data,
      TRIAL_PORT: port,
      TRIAL_THREAD: thread,
      TRIAL_INSTANCE: account,
    },
    stdio: ["ignore", "pipe", "ignore"],
    detached: true,
  },
);
const authorization = await new Promise((resolve, reject) => {
  child.on("exit", () => reject(new Error("The Rust server did not start")));
  NodeReadline.createInterface({ input: child.stdout }).on("line", (line) => {
    if (line.startsWith("key ")) resolve(line.slice(4));
  });
});
const url = `http://127.0.0.1:${port}/mcp`;
for (let tries = 0; tries < 50; tries += 1) {
  if (await post(url, authorization, {}).catch(() => null)) break;
  await new Promise((resolve) => setTimeout(resolve, 100));
}
const keys = [keyFrom(input), { url, authorization }];
const results = [];
const report = (name, left, right) => {
  const found = differences(left, right);
  results.push(found.length === 0);
  console.log(found.length === 0 ? "same     " : "DIFFERENT", name);
  for (const line of found) console.log("   ", line);
};
const message = (method, params, id = 1) => ({ jsonrpc: "2.0", id, method, params });

try {
  const agents = await Promise.all(keys.map(open));
  const ports = (value) =>
    JSON.parse(JSON.stringify(value).replaceAll(/127\.0\.0\.1:\d+/g, "HOST"));
  const raw = async (name, run) => {
    const answers = await Promise.all(keys.map((key, index) => run(key, agents[index])));
    for (const answer of answers) {
      answer.session &&= "some";
      delete answer.body?.result?.serverInfo?.version;
    }
    report(name, ...answers.map(ports));
  };
  const plain = message("ping");
  await raw("no key", (key) => post(key.url, null, plain));
  await raw("a wrong key", (key) => post(key.url, "Bearer abc", plain));
  await raw("another scheme", (key) => post(key.url, "Basic abc", plain));
  await raw("a page with a good key", (key, agent) =>
    post(key.url, key.authorization, plain, { ...agent.headers, origin: "http://127.0.0.1:5733" }),
  );
  await raw("no session", (key) => post(key.url, key.authorization, plain));
  await raw("a wrong session", (key) =>
    post(key.url, key.authorization, plain, { "mcp-session-id": "nope" }),
  );
  await raw("a new session", (key) =>
    post(
      key.url,
      key.authorization,
      message("initialize", {
        protocolVersion: "1999-01-01",
        capabilities: {},
        clientInfo: { name: "a", version: "1" },
      }),
    ),
  );
  await raw("another protocol", (key, agent) =>
    post(key.url, key.authorization, plain, {
      ...agent.headers,
      "mcp-protocol-version": "1999-01-01",
    }),
  );
  await raw("several at once", (key, agent) =>
    post(key.url, key.authorization, [plain, plain], agent.headers),
  );
  await raw("not JSON", (key, agent) => post(key.url, key.authorization, "{", agent.headers));
  await raw("no version", (key, agent) =>
    post(key.url, key.authorization, { id: 3, method: "ping" }, agent.headers),
  );
  await raw("a notification", (key, agent) =>
    post(
      key.url,
      key.authorization,
      { jsonrpc: "2.0", method: "notifications/initialized" },
      agent.headers,
    ),
  );
  await raw("GET", (key, agent) => post(key.url, key.authorization, "", agent.headers, "GET"));
  for (const [method, params] of [
    ["ping"],
    ["nope/x", {}],
    ["resources/list", {}],
    ["prompts/list", {}],
    ["logging/setLevel", { level: "info" }],
    ["tools/call", {}],
    ["tools/call", { name: "nope", arguments: {} }],
    ["tools/call", { name: "t3_project_list" }],
  ])
    await raw(`${method} ${JSON.stringify(params ?? null)}`, (_, agent) =>
      agent.call(method, params),
    );

  const lists = await Promise.all(agents.map((agent) => agent.call("tools/list", {})));
  const [original, ours] = lists.map(({ body }) => body.result.tools);
  const answered = new Set(ours.map((tool) => tool.name));
  report(
    "the descriptions",
    original.filter((tool) => answered.has(tool.name)),
    ours,
  );

  const { CALLS } = await import("./agent-tool-calls.mjs");
  for (const [name, args] of CALLS({ thread })) {
    if (!answered.has(name)) continue;
    const answers = await Promise.all(agents.map((agent) => agent.tool(name, args)));
    report(`${name} ${JSON.stringify(args).slice(0, 90)}`, ...answers);
  }
  await raw("the end of a session", (key, agent) =>
    post(key.url, key.authorization, "", agent.headers, "DELETE"),
  );
  await raw("after its end", (key, agent) =>
    post(key.url, key.authorization, plain, agent.headers),
  );
  const left = original.filter((tool) => !answered.has(tool.name)).map((tool) => tool.name);
  console.log(`${results.filter(Boolean).length} of ${results.length} the same`);
  console.log(`${answered.size} tools answered, not yet: ${left.join(", ")}`);
} finally {
  process.kill(-child.pid);
}
process.exit(results.every(Boolean) ? 0 : 1);
