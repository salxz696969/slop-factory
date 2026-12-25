// Makes a large test database from a small one: 300 threads, and one thread of 400 turns.
//   node make-data.mjs <data folder with statev2.sqlite> <new folder>
// Give it a test data folder that has one finished Replay thread, not the one you work in.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";

const [source, target] = process.argv.slice(2);
if (!source || !target || NodeFS.existsSync(target)) {
  console.error("Usage: node make-data.mjs <data folder> <folder that does not exist yet>");
  process.exit(1);
}
const data = NodePath.join(target, "userdata");
NodeFS.mkdirSync(data, { recursive: true });
const original = new NodeSqlite.DatabaseSync(NodePath.join(source, "statev2.sqlite"), {
  readOnly: true,
});
await NodeSqlite.backup(original, NodePath.join(data, "statev2.sqlite"));
original.close();
NodeFS.cpSync(NodePath.join(source, "secrets"), NodePath.join(data, "secrets"), {
  recursive: true,
});
for (const file of ["environment-id", "settings.json", "keybindings.json"]) {
  if (NodeFS.existsSync(NodePath.join(source, file)))
    NodeFS.copyFileSync(NodePath.join(source, file), NodePath.join(data, file));
}

const db = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"));
const P = "orchestration_v2_projection_";
const template = db
  .prepare(
    `SELECT t.thread_id AS thread, r.run_id AS run FROM ${P}threads t
     JOIN ${P}runs r ON r.thread_id = t.thread_id AND r.ordinal = 1 AND r.status = 'completed'
     WHERE json_extract(t.payload_json, '$.forkedFrom') IS NULL
     ORDER BY (SELECT count(*) FROM ${P}turn_items i WHERE i.run_id = r.run_id) DESC LIMIT 1`,
  )
  .get();
if (!template) throw new Error("No thread with a finished first turn to copy.");
const T = template.thread;
const encoded = encodeURIComponent(T);
const rowsOf = (table) => db.prepare(`SELECT * FROM ${P}${table} WHERE thread_id = ?`).all(T);
const insert = (table, row) => {
  const names = Object.keys(row);
  db.prepare(`INSERT OR REPLACE INTO ${table} (${names}) VALUES (${names.map(() => "?")})`).run(
    ...Object.values(row),
  );
};

const perThread = [
  "threads",
  "provider_threads",
  "provider_sessions",
  "provider_session_bindings",
  "checkpoint_scopes",
].map((table) => [table, rowsOf(table)]);
const perTurn = [
  "runs",
  "run_attempts",
  "nodes",
  "provider_turns",
  "messages",
  "plans",
  "turn_items",
].map((table) => [
  table,
  rowsOf(table).filter((row) =>
    table === "provider_turns" ? row.ordinal === 1 : row.run_id === template.run,
  ),
]);
const ids = new Set(
  perTurn
    .flatMap(([, rows]) => rows.map((row) => JSON.parse(row.payload_json).id))
    .filter((id) => id !== T),
);
// The first message has its thread's id, so it gets a name of its own before the others are renamed.
const FIRST_MESSAGE = "first-message";
const isMessageKey = (key, record) =>
  key === "messageId" || key === "userMessageId" || (key === "id" && record.role !== undefined);

const mapStrings = (value, change, key, record) => {
  if (typeof value === "string") return change(value, key, record);
  if (Array.isArray(value)) return value.map((entry) => mapStrings(entry, change, key, record));
  if (value === null || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([name, entry]) => [name, mapStrings(entry, change, name, value)]),
  );
};

function renamer(thread, number, turn) {
  const suffix = `~${thread}~${turn}`;
  const at = (text) => {
    const minutes = Date.UTC(2026, 9, 1) + turn * 60_000;
    return new Date(minutes + (Date.parse(text) % 60_000)).toISOString();
  };
  return (text, key, record) => {
    if (text === T && isMessageKey(key, record)) return `message:${thread}:${turn}`;
    if (turn && /^\d{4}-\d\d-\d\dT[\d:.]+Z$/.test(text)) return at(text);
    return (ids.has(text) ? text + suffix : text)
      .replaceAll(encoded, encodeURIComponent(thread))
      .replaceAll(T, thread)
      .replaceAll("provider-thread:", `provider-thread:${number}-`);
  };
}

function addThread(thread, number, turns, title) {
  const rename = renamer(thread, number, 0);
  for (const [table, rows] of perThread) {
    for (const row of rows) {
      const next = mapStrings(row, rename);
      if (row.payload_json)
        next.payload_json = JSON.stringify(mapStrings(JSON.parse(row.payload_json), rename));
      if (table === "threads") {
        next.title = title;
        const payload = { ...JSON.parse(next.payload_json), title };
        // Every thread of "My laptop" has a folder of its own. Sharing one is a lot of extra work
        // for the original, which looks at all threads of a folder when one of them is archived.
        if (payload.worktreePath) payload.worktreePath += `-${number}`;
        next.payload_json = JSON.stringify(payload);
      }
      insert(P + table, next);
    }
  }
  for (let turn = 1; turn <= turns; turn += 1) {
    const change = renamer(thread, number, turn);
    for (const [table, rows] of perTurn) {
      for (const row of rows) {
        const first = table === "messages" && row.message_id === T;
        const next = mapStrings(
          { ...row, ...(first ? { message_id: FIRST_MESSAGE } : {}) },
          change,
        );
        if (first) next.message_id = `message:${thread}:${turn}`;
        const payload = mapStrings(JSON.parse(row.payload_json), change);
        if (table === "runs") payload.checkpointId = null;
        if (table === "runs" || table === "provider_turns") next.ordinal = payload.ordinal = turn;
        if (table === "turn_items")
          next.ordinal = payload.ordinal = turn * 1_000_000 + (payload.ordinal % 1_000_000);
        // A person's turns, because the app opens a thread at its last ten of those.
        if (payload.role === "user" || payload.type === "user_message") {
          Object.assign(payload, { createdBy: "user", creationSource: "web" });
        }
        next.payload_json = JSON.stringify(payload);
        insert(P + table, next);
        if (table === "turn_items") {
          insert("orchestration_v2_turn_item_positions", {
            thread_id: thread,
            turn_item_id: next.turn_item_id,
            ordinal: next.ordinal,
          });
        }
      }
    }
  }
}

db.exec("BEGIN");
addThread("bench-long", 9999, 400, "Long thread");
for (let number = 0; number < 300; number += 1)
  addThread(`bench-${number}`, number, 3, `Thread ${number}`);
db.exec("COMMIT; ANALYZE; PRAGMA wal_checkpoint(TRUNCATE)");
const count = (table) => db.prepare(`SELECT count(*) AS n FROM ${P}${table}`).get().n;
console.log(
  `${count("threads")} threads, ${count("runs")} turns, ${count("turn_items")} timeline rows in ${data}`,
);
db.close();
