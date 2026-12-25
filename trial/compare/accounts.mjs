// Compares what both servers say about accounts: limits, sign-in, commands, models.
//   trial/compare/sandbox.sh node trial/compare/accounts.mjs [account...]
import * as NodeAssert from "node:assert/strict";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { connect } from "../../rust/standins/client.mjs";
import { cookieOf, folders, root, SIDES, sleep, startServer, stop } from "./stage.mjs";

const standins = NodePath.join(import.meta.dirname, "../../rust/standins");
const homes = NodePath.join(root, "account-homes");
const only = process.argv.slice(2);
const account = (driver, id, variables = {}) => [
  id,
  {
    driver,
    enabled: true,
    environment: Object.entries(variables).map(([name, value]) => ({
      name,
      value,
      sensitive: false,
    })),
    config: {
      binaryPath: NodePath.join(standins, driver === "codex" ? "codex.mjs" : "claude.mjs"),
      homePath: NodePath.join(homes, id),
    },
  },
];
const accounts = [
  account("codex", "codex"),
  account("claudeAgent", "claudeAgent"),
  account("codex", "codexPlan", { STANDIN_PLAN: "1" }),
  account("claudeAgent", "claudePlan", { STANDIN_PLAN: "1" }),
];
/** Without times, which differ. */
const plain = (value, side) =>
  JSON.parse(JSON.stringify(value).replaceAll(folders(side).home, "HOME"), (key, one) =>
    key === "checkedAt" ? "a time" : one,
  );

const servers = [];
const windows = {};
let wrong = 0;
function compare(what, ts, rs) {
  try {
    NodeAssert.deepEqual(rs, ts);
    console.log(`same: ${what}`);
  } catch (error) {
    wrong++;
    console.log(`DIFFERENT: ${what}\n${error.message}`);
  }
}
try {
  for (const side of ["ts", "rs"]) {
    const { home, data } = folders(side);
    NodeFS.rmSync(home, { recursive: true, force: true });
    NodeFS.mkdirSync(data, { recursive: true });
    const settings = { providerInstances: Object.fromEntries(accounts), automaticTitles: false };
    NodeFS.writeFileSync(NodePath.join(data, "settings.json"), JSON.stringify(settings));
  }
  for (const [id] of accounts) NodeFS.mkdirSync(NodePath.join(homes, id), { recursive: true });
  const seen = {};
  await Promise.all(
    ["ts", "rs"].map(async (side) => {
      const server = await startServer(side);
      servers.push(server);
      const window = await connect(SIDES[side].server, await cookieOf(side, server.code));
      windows[side] = window;
      // As the web app asks.
      window
        .call(
          "subscribeServerConfig",
          { usageLimitsCommand: true, workspaceSnapshotsOnDemand: true, usageLimitSources: true },
          (event) => {
            const config = event.config ?? event.payload;
            if (config?.providers) seen[side] = config.providers;
          },
        )
        .catch(() => {});
    }),
  );
  const both = (work) => Promise.all(["ts", "rs"].map(work));
  const ready = (side) =>
    accounts.every(([id]) => {
      const one = seen[side]?.find(({ instanceId }) => instanceId === id);
      return one?.installed && one.usageLimits;
    });
  const until = async (test) => {
    for (const end = Date.now() + 20_000; Date.now() < end && !test();) await sleep(50);
  };
  await both((side) => until(() => ready(side)));
  await sleep(300);
  const show = (when) => {
    for (const [id] of accounts) {
      if (only.length && !only.includes(id)) continue;
      const [ts, rs] = ["ts", "rs"].map((side) =>
        plain(seen[side].find(({ instanceId }) => instanceId === id) ?? {}, side),
      );
      for (const field of new Set([...Object.keys(ts), ...Object.keys(rs)]))
        compare(`${when}, ${id}.${field}`, ts[field], rs[field]);
    }
  };
  show("at the start");
  // A turn, in which the agent says that more is used.
  await both(async (side) => {
    const { projectId } = await windows[side].call("projects.ensureScratch", {});
    for (const [id, model] of [
      ["codexPlan", "gpt-6-luna"],
      ["claudePlan", "claude-sonnet-5-6"],
    ])
      await windows[side].call("orchestration.launchThread", {
        commandId: NodeCrypto.randomUUID(),
        threadId: NodeCrypto.randomUUID(),
        projectId,
        title: "limits",
        generateTitle: false,
        modelSelection: { instanceId: id, model },
        runtimeMode: "full-access",
        interactionMode: "default",
        workspaceStrategy: { type: "root" },
        initialMessage: { messageId: NodeCrypto.randomUUID(), text: "hello", attachments: [] },
      });
  });
  const used = (side, id) =>
    seen[side].find(({ instanceId }) => instanceId === id)?.usageLimits.windows[0]?.usedPercent;
  await both((side) =>
    until(() => used(side, "codexPlan") === 35 && used(side, "claudePlan") === 50),
  );
  show("after a turn");
  await both((side) =>
    windows[side].call("server.refreshProviders", { limitsOnly: true, fresh: true }),
  );
  await sleep(500);
  show("after asking again");
} finally {
  await Promise.all(servers.map((server) => stop(server)));
}
console.log(wrong ? `${wrong} different` : "all the same");
process.exit(wrong ? 1 : 0);
