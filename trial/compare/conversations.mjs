// Holds the conversations of `rust/standins/drive.mjs` on both servers and shows which stored
// records differ, and what the agents said.
//   trial/compare/sandbox.sh node trial/compare/conversations.mjs [scenario...]
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { cookieOf, folders, root, SIDES, start, startServer, stop } from "./stage.mjs";

const names = process.argv.slice(2);
const standin = (name) => NodePath.join(import.meta.dirname, "../../rust/standins", name);
const servers = [];
const out = (side) => NodePath.join(root, `events-${side}`);
try {
  await Promise.all(
    ["ts", "rs"].map(async (side) => {
      const { home, data } = folders(side);
      NodeFS.rmSync(home, { recursive: true, force: true });
      NodeFS.rmSync(out(side), { recursive: true, force: true });
      NodeFS.mkdirSync(data, { recursive: true });
      const account = (driver, program) => ({
        driver,
        enabled: true,
        environment: [{ name: "STANDIN_MEMORY", value: "1", sensitive: false }],
        config: { binaryPath: standin(program), homePath: NodePath.join(home, program) },
      });
      const providerInstances = {
        codex: account("codex", "codex.mjs"),
        claudeAgent: account("claudeAgent", "claude.mjs"),
      };
      for (const program of ["codex.mjs", "claude.mjs"])
        NodeFS.mkdirSync(NodePath.join(home, program));
      NodeFS.writeFileSync(
        NodePath.join(data, "settings.json"),
        JSON.stringify({ providerInstances }),
      );
      const server = await startServer(side);
      servers.push(server);
      const cookie = await cookieOf(side, server.code);
      const database = NodePath.join(data, "statev2.sqlite");
      const drive = start(
        process.execPath,
        [standin("drive.mjs"), String(SIDES[side].server), cookie, database, out(side), ...names],
        { log: `drive-${side}` },
      );
      await new Promise((resolve) => drive.once("exit", resolve));
      if (drive.exitCode) console.log(side, NodeFS.readFileSync(drive.log, "utf8"));
    }),
  );
} finally {
  await Promise.all(servers.map((server) => stop(server)));
}

const read = (side, file) =>
  NodeFS.readFileSync(NodePath.join(out(side), file), "utf8")
    .split("\n")
    .filter((line) => line.startsWith("{"))
    .map((line) => JSON.parse(line));
/** The last state of each record, by kind and order. */
function records(events) {
  const last = new Map();
  for (const { type, payload } of events) {
    const kind = type.replace(/\.[^.]*$/, "");
    last.set(`${kind} ${payload.id ?? payload.providerSessionId ?? ""}`, { kind, payload });
  }
  const count = new Map();
  return new Map(
    [...last.values()].map(({ kind, payload }) => {
      const name = [kind, payload.type, payload.title].filter(Boolean).join(" ");
      count.set(name, (count.get(name) ?? 0) + 1);
      return [`${name} #${count.get(name)}`, payload];
    }),
  );
}
function differences(ts, rs, path = "") {
  if (JSON.stringify(ts) === JSON.stringify(rs)) return [];
  const both = [ts, rs].every((one) => one && typeof one === "object");
  if (!both || Array.isArray(ts) !== Array.isArray(rs))
    return [
      `${path}: ${JSON.stringify(ts)?.slice(0, 300)} -> ${JSON.stringify(rs)?.slice(0, 300)}`,
    ];
  const keys = new Set([...Object.keys(ts), ...Object.keys(rs)]);
  return [...keys].flatMap((key) => differences(ts[key], rs[key], `${path}.${key}`));
}
for (const file of NodeFS.readdirSync(out("ts"))) {
  const [ts, rs] = ["ts", "rs"].map((side) => records(read(side, file)));
  console.log(`\n## ${file.replace(".ndjson", "")}`);
  for (const [side, all] of [
    ["ts", ts],
    ["rs", rs],
  ])
    for (const [, { type, text }] of all)
      if (type === "assistant_message") console.log(`${side} said: ${text?.slice(0, 400)}`);
  for (const name of new Set([...ts.keys(), ...rs.keys()])) {
    if (!ts.has(name)) console.log(`only rs: ${name}`);
    else if (!rs.has(name))
      console.log(`only ts: ${name} ${JSON.stringify(ts.get(name)).slice(0, 600)}`);
    else for (const line of differences(ts.get(name), rs.get(name))) console.log(`${name}${line}`);
  }
}
process.exit(0);
