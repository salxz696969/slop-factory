// Signs in and out of accounts on both servers and compares what a window sees.
//   trial/compare/sandbox.sh node trial/compare/signin.mjs <claude|codex>
import * as NodeAssert from "node:assert/strict";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { connect } from "../../rust/standins/client.mjs";
import { cookieOf, folders, root, SIDES, sleep, startServer, stop } from "./stage.mjs";

const standins = NodePath.join(import.meta.dirname, "../../rust/standins");
const account = (side, driver, id, home = id, variables = []) => {
  const homePath = NodePath.join(root, side, "homes", home);
  NodeFS.mkdirSync(homePath, { recursive: true });
  const program = driver === "codex" ? "codex.mjs" : "claude.mjs";
  const environment = variables.map((name) => ({ name, value: "1", sensitive: false }));
  const config = { binaryPath: NodePath.join(standins, program), homePath };
  return [id, { driver, enabled: true, environment, config }];
};
/** Each try: the account, what is asked, and the phase to wait for. */
const ofClaude = ([id]) => id === "claudeAgent" || id === "twin";
const chosen = (step) => !process.argv[2] || ofClaude(step) === (process.argv[2] === "claude");
const steps = [
  ["claudeAgent", "logout", {}],
  ["claudeAgent", "start", { callbackMode: "client" }, "waiting"],
  ["claudeAgent", "complete", { callbackUrl: "two words" }],
  ["claudeAgent", "start", { callbackMode: "client" }],
  ["twin", "start", {}],
  ["claudeAgent", "complete", { callbackUrl: "good" }, "succeeded"],
  ["claudeAgent", "complete", { callbackUrl: "good" }],
  ["claudeAgent", "start", { callbackMode: "client", methodId: "console" }, "waiting"],
  ["claudeAgent", "complete", { callbackUrl: "bad" }, "failed"],
  ["claudeAgent", "start", { callbackMode: "server", methodId: "sso" }, "waiting"],
  ["claudeAgent", "complete", { callbackUrl: "good" }],
  ["claudeAgent", "cancel", {}],
  ["claudeAgent", "start", { methodId: "nothing" }, "failed"],
  ["claudeAgent", "removeMethod", { methodId: "claudeai" }],
  ["codex", "logout", {}],
  ["codex", "start", { methodId: "apiKey" }, "waiting"],
  [
    "codex",
    "respond",
    { interactionId: "apiKey", response: { type: "credentials", values: { apiKey: " " } } },
  ],
  [
    "codex",
    "respond",
    { interactionId: "other", response: { type: "credentials", values: { apiKey: "x" } } },
  ],
  [
    "codex",
    "respond",
    { interactionId: "apiKey", response: { type: "credentials", values: { apiKey: "sk-bad" } } },
    "failed",
  ],
  ["codex", "start", { methodId: "apiKey" }, "waiting"],
  [
    "codex",
    "respond",
    { interactionId: "apiKey", response: { type: "credentials", values: { apiKey: "sk-good" } } },
    "succeeded",
  ],
  ["codex", "start", { callbackMode: "client" }, "waiting"],
  ["codex", "cancel", {}],
  ["codex", "start", { callbackMode: "server" }, "succeeded"],
  // It shares all but its sign-in with "codex", which stays signed in.
  ["apart", "start", { methodId: "apiKey" }, "waiting"],
  [
    "apart",
    "respond",
    { interactionId: "apiKey", response: { type: "credentials", values: { apiKey: "sk-good" } } },
    "succeeded",
  ],
  ["codex", "cancel", {}],
  ["apart", "logout", {}],
  ["codex", "cancel", {}],
  ["refusing", "start", { callbackMode: "client" }, "failed"],
  ["gone", "start", {}],
];

async function play(side) {
  const { data } = folders(side);
  NodeFS.rmSync(NodePath.join(root, side), { recursive: true, force: true });
  NodeFS.mkdirSync(data, { recursive: true });
  const accounts = [
    account(side, "claudeAgent", "claudeAgent"),
    account(side, "claudeAgent", "twin", "claudeAgent"),
    account(side, "codex", "codex"),
    account(side, "codex", "refusing", "refusing", ["STANDIN_NO_DEVICE_CODE"]),
    account(side, "codex", "apart", "codex"),
  ];
  accounts.at(-1)[1].config.shadowHomePath = NodePath.join(root, side, "homes", "apart");
  NodeFS.writeFileSync(
    NodePath.join(data, "settings.json"),
    JSON.stringify({ providerInstances: Object.fromEntries(accounts) }),
  );
  const server = await startServer(side);
  const out = [];
  try {
    const cookie = await cookieOf(side, server.code);
    const window = await connect(SIDES[side].server, cookie);
    let providers = [];
    window
      .call("subscribeServerConfig", { usageLimitsCommand: true }, (event) => {
        providers = (event.config ?? event.payload)?.providers ?? providers;
      })
      .catch(() => {});
    const seen = {};
    for (const [id] of accounts)
      window
        .call("provider.auth.subscribe", { instanceId: id }, (state) => (seen[id] = state))
        .catch((error) => (seen[id] = error.message));
    const until = async (test) => {
      for (const end = Date.now() + 15000; Date.now() < end && !test();) await sleep(20);
    };
    await until(() => providers.length >= 5 && providers.every(({ installed }) => installed));
    await sleep(500);
    for (const [instanceId, what, more, phase] of steps.filter(chosen)) {
      const begun = Date.now();
      const flowId = seen[instanceId]?.flowId ?? "none";
      const answer = await window
        .call(`provider.auth.${what}`, {
          instanceId,
          ...(what === "start" || what === "logout" || what === "removeMethod" ? {} : { flowId }),
          ...more,
        })
        .catch((error) => JSON.parse(error.message)[0].error ?? error.message);
      if (phase) await until(() => seen[instanceId]?.phase === phase);
      // The state after a failed or finished try comes a moment before the account's.
      await sleep(phase === "waiting" || (more.callbackUrl && !phase) ? 100 : 800);
      const provider = providers.find((one) => one.instanceId === instanceId);
      const plain = (value) =>
        JSON.parse(
          JSON.stringify(value ?? null).replaceAll(NodePath.join(root, side), "ROOT"),
          (key, one) =>
            key === "expiresAt" && one
              ? "a time"
              : key === "cause"
                ? undefined
                : typeof one === "string" && /^[0-9a-f]{8}-[0-9a-f-]{27}$/.test(one)
                  ? "an id"
                  : one,
        );
      out.push({
        step: `${instanceId} ${what} ${JSON.stringify(more)}`,
        answer: plain(answer),
        seen: plain(seen[instanceId]),
        auth: plain(provider?.auth),
        status: provider?.status,
        message: plain(provider?.message),
        took: Date.now() - begun,
      });
    }
    NodeAssert.doesNotMatch(NodeFS.readFileSync(server.log, "utf8"), /sk-good|sk-bad/);
  } finally {
    await stop(server);
  }
  return out;
}

const [ts, rs] = await Promise.all(["ts", "rs"].map(play));
let wrong = 0;
for (const [index, expected] of ts.entries())
  for (const field of ["answer", "seen", "auth", "status", "message"]) {
    try {
      NodeAssert.deepEqual(rs[index][field], expected[field]);
    } catch (error) {
      wrong++;
      console.log(`DIFFERENT: ${expected.step}: ${field}\n${error.message}`);
    }
  }
for (const [index, { step, seen, took }] of ts.entries())
  console.log(`${step}: ${seen?.phase} ${seen?.message} (${took} and ${rs[index].took} ms)`);
console.log(wrong ? `${wrong} different` : "all the same");
process.exit(wrong ? 1 : 0);
