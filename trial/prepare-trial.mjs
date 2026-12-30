#!/usr/bin/env node
// Copies a data folder for a trial of the Rust only version, so that nothing goes on by itself in the
// copy: no replies, waiting messages, scheduled tasks or removals. The original is only read, also
// while Slop Factory uses it. REAL-DATA.md says what is safe and what is not.
//   node prepare-trial.mjs <data folder> <new folder>
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import * as NodeURL from "node:url";

/** `KNOWN_MIGRATION` in rust/src/db.rs: the server starts with no other version. */
const KNOWN_MIGRATION = 179;
const DATABASE = "statev2.sqlite";
/** The Rust server does not start in a folder that has this file (`HALF_COPY` in home.rs). */
const HALF = `${DATABASE}.importing`;
const V2 = "orchestration_v2_projection_";

class Refusal extends Error {}
const refuse = (message) => {
  throw new Refusal(message);
};
const about = (path, follow = false) =>
  (follow ? NodeFS.statSync : NodeFS.lstatSync)(path, { throwIfNoEntry: false, bigint: true });
const above = (path) => {
  const all = [path];
  while (NodePath.dirname(all.at(-1)) !== all.at(-1)) all.push(NodePath.dirname(all.at(-1)));
  return all;
};
/** Two names of one folder can differ, as with a link, a drive letter for a folder or capitals. */
const isSame = (one, other) => one.dev === other.dev && one.ino === other.ino;
const isWithin = (path, folder) => {
  const wanted = about(folder, true);
  return above(path).some((part) => {
    const found = about(part, true);
    return (
      part === folder || (found !== undefined && wanted !== undefined && isSame(found, wanted))
    );
  });
};
/** The place on the disk, also when the last parts of the path do not exist yet. */
const real = (path) => {
  const known = above(NodePath.resolve(path)).find((part) => about(part, true));
  if (!known) refuse(`The drive or folder of ${path} does not exist.`);
  return NodePath.join(
    NodeFS.realpathSync.native(known),
    NodePath.relative(known, NodePath.resolve(path)),
  );
};
const expand = (path) => path.replace(/^~(?=$|[\\/])/, () => NodeOS.homedir());

function places(from, to) {
  if (!about(from, true)?.isDirectory()) refuse(`${from} is no folder.`);
  const source = NodeFS.realpathSync.native(from);
  if (!about(NodePath.join(source, DATABASE), true)?.isFile())
    refuse(
      `${from} holds no ${DATABASE}. Name the data folder itself, the one with settings.json.`,
    );
  const asked = NodePath.resolve(to);
  if (about(asked)) refuse(`${to} exists already. Name a folder that does not exist yet.`);
  const target = real(asked);
  if (about(target)) refuse(`${to} exists already. Name a folder that does not exist yet.`);
  if (isWithin(target, source)) refuse(`${to} is inside the folder it is copied from.`);
  if ([asked, target].some((path) => path.split(/[\\/]/).some((part) => /^\.t3$/i.test(part))))
    refuse(`${to} is inside a folder named .t3. That one belongs to the normal Slop Factory.`);
  // The server also uses folders beside its data folder, and two servers must not share them.
  const parent = NodePath.dirname(target);
  const beside = about(parent, true);
  if (beside && isSame(beside, about(NodePath.dirname(source), true)))
    refuse(`${to} is beside the folder it is copied from. Put it into a new folder of its own.`);
  const taken = ["scratch", "worktrees", "window"].find((name) =>
    about(NodePath.join(parent, name)),
  );
  if (taken)
    refuse(
      `${parent} already has a folder "${taken}" of another copy. Choose a new folder around it.`,
    );
  return { source, target };
}

/** Opens the original so that SQLite changes no file in its folder, not even one of its own. */
function openSource(file) {
  const address = NodeURL.pathToFileURL(file);
  const stamp = () => {
    const { mtimeNs, size } = about(file, true);
    return `${mtimeNs} ${size}`;
  };
  const hasLog = () => (about(`${file}-wal`)?.size ?? 0n) > 0n;
  // Without a log no server has it open, and SQLite would make one for itself.
  const resting = !hasLog();
  const before = stamp();
  address.search = resting ? "?mode=ro&immutable=1" : "?mode=ro&readonly_shm=1";
  const source = new NodeSqlite.DatabaseSync(address, { readOnly: true, timeout: 10_000 });
  const check = () => {
    if (resting && (hasLog() || stamp() !== before))
      refuse("Slop Factory started while its data was copied. Run this again.");
  };
  return { source, check };
}

const SECRET_NAME =
  /(?:^|[^a-z])(?:api|access|auth|management|private|client|secret)?_?-?(?:key|token|tokens|secret|secrets|password|passwords|credential|credentials|authorization)$/i;
const SPLIT = /([a-z0-9])([A-Z])/g;
const isSecretName = (name) => SECRET_NAME.test(name.replace(SPLIT, "$1_$2"));
const SECRET_WORDS = /(?:key|token|secret|password|authorization|bearer)/i;

/** Takes what may be a key or token out of the settings. Gives the accounts that lose one. */
function withoutSecrets(settings) {
  const accounts = new Set();
  let count = 0;
  const clear = (value) => {
    if (typeof value === "string") {
      if (value) count++;
      return "";
    }
    if (Array.isArray(value)) return value.map(clear);
    if (value && typeof value === "object")
      return Object.fromEntries(Object.entries(value).map(([name, one]) => [name, clear(one)]));
    return value;
  };
  const walk = (value) => {
    if (typeof value === "string") {
      // A name and password in a web address.
      return value.replace(/(\w:\/\/)[^\s/@]+@/g, (_, start) => (count++, start));
    }
    if (Array.isArray(value)) return value.map(walk);
    if (!value || typeof value !== "object") return value;
    const isVariable = typeof value.name === "string" && "value" in value;
    if (
      isVariable &&
      (value.sensitive === true || value.valueRedacted || isSecretName(value.name))
    ) {
      if (value.value) count++;
      const { value: _, ...rest } = value;
      return { ...rest, value: "", sensitive: true, valueRedacted: true };
    }
    return Object.fromEntries(
      Object.entries(value).map(([name, one]) => [
        name,
        isSecretName(name) || name === "headers" ? clear(one) : walk(one),
      ]),
    );
  };
  for (const [id, account] of Object.entries(settings.providerInstances ?? {})) {
    const before = count;
    const config = account?.config;
    // They can hold a whole sign-in, as in `--settings {"env":…}`.
    if (typeof config?.launchArgs === "string" && SECRET_WORDS.test(config.launchArgs)) {
      config.launchArgs = "";
      count++;
    }
    settings.providerInstances[id] = walk(account);
    const variables = settings.providerInstances[id]?.environment;
    const hidden = Array.isArray(variables) && variables.some((one) => one?.valueRedacted);
    if (hidden || count !== before) accounts.add(id);
  }
  if (settings.secretProviders) {
    count += Object.keys(settings.secretProviders).length;
    delete settings.secretProviders;
  }
  return { settings: walk(settings), accounts, count };
}

/** What a server may do by itself to threads, agents, worktrees and repositories. */
const OFF = {
  autoResumeLimitedThreads: false,
  snoozeLimitedThreads: false,
  autoUpdateProviders: false,
  backgroundCompactionEnabled: false,
  compactIdleThreads: false,
  defaultAutoPull: false,
  projectAutoPullOverrides: {},
  deleteOldToolCalls: false,
  workflowsEnabled: false,
  worktreeCleanup: null,
  storageCleanup: undefined,
  idleCompaction: undefined,
};

function trialSettings(text, source, target) {
  let settings;
  try {
    // People write it too: with comments, and a comma after the last entry.
    const plain = text
      .replace(/^\uFEFF/, "")
      .replace(/("(?:\\.|[^"\\])*")|\/\/[^\n]*|\/\*[^]*?\*\//g, (_, words) => words ?? "")
      .replace(/("(?:\\.|[^"\\])*")|,(?=\s*[}\]])/g, (_, words) => words ?? "");
    settings = JSON.parse(plain);
  } catch {
    settings = undefined;
  }
  if (!settings || typeof settings !== "object" || Array.isArray(settings))
    refuse("settings.json of the original cannot be read, so nothing was copied.");
  for (const [name, value] of Object.entries(OFF)) if (name in settings) settings[name] = value;
  for (const own of Object.values(settings.projectSettingsOverrides ?? {}))
    for (const name of Object.keys(OFF)) if (own && typeof own === "object") delete own[name];
  // New worktrees belong to the trial. Those from before stay known.
  if (settings.worktreesDirectory) {
    settings.previousWorktreesDirectories = [
      ...(settings.previousWorktreesDirectories ?? []),
      settings.worktreesDirectory,
    ];
    settings.worktreesDirectory = "";
  }
  // The sign-in of an account can be in the data folder. The copy must not write to that one.
  const moved = new Set();
  for (const [id, account] of Object.entries(settings.providerInstances ?? {})) {
    const own = (path) => {
      if (typeof path !== "string" || !path.trim()) return path;
      const place = NodePath.resolve(expand(path.trim()));
      if (!isWithin(place, source)) return path;
      moved.add(id);
      return NodePath.join(target, "homes", id);
    };
    const config = account?.config;
    for (const name of ["homePath", "shadowHomePath"])
      if (config && name in config) config[name] = own(config[name]);
    const variables = Array.isArray(account?.environment) ? account.environment : [];
    for (const one of variables)
      if (["CODEX_HOME", "CLAUDE_CONFIG_DIR"].includes(one?.name)) one.value = own(one.value);
  }
  const clean = withoutSecrets(settings);
  return { ...clean, accounts: new Set([...moved, ...clean.accounts]) };
}

/** Changes the copy so that no thread, task or workflow goes on. Gives how much of each. */
function quiet(db) {
  const now = new Date().toISOString();
  const counts = [];
  const run = (sql, ...values) => Number(db.prepare(sql).run(...values).changes);
  const note = (what, count) => counts.push([what, count]);
  const placeholders = (list) => list.map((one) => `'${one}'`).join(", ");
  const BUSY = ["preparing", "starting", "running", "waiting"];
  const end = (table, statuses, more = "") =>
    run(
      `UPDATE ${V2}${table} SET status = 'cancelled',
         payload_json = json_set(payload_json, '$.status', 'cancelled', '$.completedAt', ?)
       WHERE status IN (${placeholders(statuses)}) ${more}`,
      now,
    );
  db.exec("BEGIN IMMEDIATE");
  // A question can still be answered: the answer then starts the agent, and only a person gives it.
  // An approval cannot, because the program that asked for it is not here.
  note(
    "open questions kept, which only your answer sends on",
    run(
      `UPDATE ${V2}runtime_requests SET payload_json = json_set(payload_json, '$.responseCapability', json('{"type":"message"}'))
       WHERE status = 'pending' AND kind = 'user_input'`,
    ),
  );
  note(
    "approvals that waited, expired",
    run(
      `UPDATE ${V2}runtime_requests SET status = 'expired', resolved_at = ?1, payload_json = json_set(payload_json,
         '$.status', 'expired', '$.resolvedAt', ?1, '$.responseCapability',
         json('{"type":"not_resumable","reason":"This is a copy for a trial."}'))
       WHERE status = 'pending' AND coalesce(json_extract(payload_json, '$.responseCapability.type'), '') <> 'message'`,
      now,
    ),
  );
  const asked = `SELECT node_id FROM ${V2}runtime_requests WHERE status = 'pending'`;
  const active = `UPDATE ${V2}runs SET status = 'cancelled', completed_at = ?1, payload_json = json_set(payload_json,
       '$.status', 'cancelled', '$.completedAt', ?1, '$.queuePosition', null, '$.queueHeld', json('false'))
     WHERE status IN`;
  note("replies that were being written, ended", run(`${active} (${placeholders(BUSY)})`, now));
  note("waiting messages, taken out of the queue", run(`${active} ('queued')`, now));
  const open = [...BUSY, "pending", "queued"];
  end("run_attempts", open);
  end("nodes", open, `AND node_id NOT IN (${asked})`);
  end("provider_turns", open);
  note("helpers of agents, ended", end("subagents", open));
  run(
    `UPDATE ${V2}subagents SET completion_delivery_state = 'disposed', payload_json = json_set(payload_json,
       '$.completionDelivery.state', 'disposed') WHERE completion_delivery_state IN ('pending', 'claimed')`,
  );
  end("turn_items", open, `AND (node_id IS NULL OR node_id NOT IN (${asked}))`);
  run(
    `UPDATE ${V2}turn_items SET payload_json = json_set(payload_json, '$.streaming', json('false'))
     WHERE json_extract(payload_json, '$.streaming') = 1`,
  );
  run(
    `UPDATE ${V2}messages SET streaming = 0, payload_json = json_set(payload_json, '$.streaming', json('false'))
     WHERE streaming = 1`,
  );
  for (const table of ["nodes", "provider_turns", "subagents"])
    run(
      `UPDATE ${V2}${table} SET completed_at = json_extract(payload_json, '$.completedAt')
       WHERE status = 'cancelled' AND completed_at IS NULL`,
    );
  note(
    "agents that were open, closed",
    run(
      `UPDATE ${V2}provider_sessions SET status = 'stopped', updated_at = ?1, payload_json = json_remove(
         json_set(payload_json, '$.status', 'stopped', '$.lastError', null, '$.updatedAt', ?1), '$.startupPhase')
       WHERE status NOT IN ('stopped', 'error')`,
      now,
    ),
  );
  run(
    `UPDATE ${V2}provider_threads SET status = iif(status = 'active', 'idle', status), payload_json = json_set(payload_json,
       '$.status', iif(status = 'active', 'idle', status), '$.pendingBackgroundTasks', json('[]'))
     WHERE status = 'active' OR json_array_length(coalesce(json_extract(payload_json, '$.pendingBackgroundTasks'), '[]')) > 0`,
  );
  note(
    "other work that was left, such as titles, snapshots and going back, cancelled",
    run(
      `UPDATE orchestration_v2_effect_outbox SET status = 'cancelled', lease_owner = NULL, lease_expires_at = NULL,
         updated_at = ?1, completed_at = ?1, last_error = 'Cancelled in a copy for a trial.'
       WHERE status IN ('pending', 'running')`,
      now,
    ),
  );
  const thread = (name) =>
    run(
      `UPDATE ${V2}threads SET payload_json = json_set(payload_json, '$.${name}', null)
       WHERE json_extract(payload_json, '$.${name}') IS NOT NULL`,
    );
  // The server asks a model how each last reply ended, unless it is written down already.
  note(
    "last replies that a model would read, left as not checked",
    run(
      `UPDATE ${V2}threads AS t SET payload_json = json_set(t.payload_json, '$.ending', json_object(
         'runId', r.run_id, 'why', '', 'kind',
         iif(coalesce(json_extract(t.payload_json, '$.lastVisitedAt'), '') >= r.completed_at, 'done', 'unknown')))
       FROM ${V2}runs AS r
       WHERE r.run_id = (SELECT run_id FROM ${V2}runs WHERE thread_id = t.thread_id ORDER BY ordinal DESC LIMIT 1)
         AND r.status = 'completed' AND t.deleted_at IS NULL
         AND coalesce(json_extract(t.payload_json, '$.ending.runId'), '') <> r.run_id`,
    ),
  );
  thread("titleRegeneration");
  thread("rollbackRequestId");
  note("threads that would go on after a limit, stopped", thread("limitRecovery"));
  run(
    `UPDATE orchestration_v2_thread_launch_workflows SET status = 'failed', updated_at = ? WHERE status NOT IN ('completed', 'failed')`,
    now,
  );
  run("DELETE FROM pending_settle_scripts");
  run("UPDATE projection_projects SET auto_pull = 0 WHERE auto_pull <> 0");
  note(
    "scheduled tasks, turned off",
    run(
      "UPDATE scheduled_tasks SET enabled = 0, next_run_at = NULL WHERE enabled <> 0 OR next_run_at IS NOT NULL",
    ),
  );
  run(`UPDATE scheduled_tasks SET webhook_token = NULL, webhook_secret = NULL, last_run_queued = 0,
    pending_outcome_thread_id = NULL, pending_outcome_message_id = NULL`);
  note(
    "workflows that ran, ended",
    run(
      `UPDATE workflow_runs SET status = 'cancelled', held = 0, updated_at = ?1, ended_at = ?1
       WHERE status IN ('running', 'waiting', 'paused')`,
      now,
    ),
  );
  // What wakes something, and what signs somebody in.
  for (const table of [
    "scheduled_task_webhook_pending",
    "scheduled_task_webhook_deliveries",
    "scheduled_task_webhook_relay_deliveries",
    "scheduled_task_webhook_replay_keys",
    "workflow_waits",
    "workflow_mail",
    "workflow_signals",
    "workflow_triggers",
    "workflow_hooks",
    "workflow_pool_places",
  ])
    run(`DELETE FROM ${table}`);
  // Browser subscriptions contain private endpoints and keys, even after a session expires.
  db.exec("DROP TABLE IF EXISTS slop_phone_push");
  let signedIn = 0;
  for (const table of [
    "auth_sessions",
    "auth_pairing_links",
    "auth_connect_devices",
    "peer_environment_links",
  ])
    signedIn += run(`DELETE FROM ${table}`);
  note("sign-ins of windows, phones and other computers, deleted", signedIn);
  db.exec("COMMIT");
  return counts;
}

/** "My laptop" is the project in the folder `scratch` beside the data. As `move_my_laptop` in home.rs. */
function moveMyLaptop(db, source, target, made) {
  const [old, next] = [source, target].map((folder) =>
    NodePath.join(NodePath.dirname(folder), "scratch"),
  );
  NodeFS.mkdirSync(next);
  made.push(next);
  const roots = db.prepare("SELECT DISTINCT workspace_root AS root FROM projection_projects").all();
  const known = about(old, true);
  const isOld = (root) => {
    const found = NodePath.isAbsolute(root) ? about(root, true) : undefined;
    return root === old || (known && found && isSame(known, found));
  };
  let before = roots.map(({ root }) => root).filter(isOld);
  if (before.length === 0)
    before = db
      .prepare(
        `SELECT p.workspace_root AS root FROM projection_projects p
         WHERE p.deleted_at IS NULL AND EXISTS (SELECT 1 FROM orchestration_events
           WHERE stream_id = p.project_id AND command_id = 'scratch-project:' || p.project_id)
         ORDER BY p.created_at DESC LIMIT 1`,
      )
      .all()
      .map(({ root }) => root);
  const change = db.prepare(
    "UPDATE projection_projects SET workspace_root = ? WHERE workspace_root = ?",
  );
  for (const root of before) change.run(next, root);
  return before;
}

/** The files that a message or a project of the copy names. Links are not followed. */
function copyAttachments(db, source, target) {
  const from = NodePath.join(source, "attachments");
  const counts = { files: 0, bytes: 0, left: 0 };
  if (!about(from, true)?.isDirectory()) return counts;
  const ID = /[\w-]*[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}(?:-[a-z0-9]{1,10})?/gi;
  const named = new Set();
  for (const sql of [
    `SELECT payload_json AS text FROM ${V2}messages`,
    `SELECT payload_json AS text FROM ${V2}runtime_requests`,
    `SELECT payload_json AS text FROM ${V2}turn_items WHERE instr(payload_json, 'ttachment') > 0`,
    "SELECT project_icon_json AS text FROM projection_projects WHERE project_icon_json IS NOT NULL",
  ])
    for (const { text } of db.prepare(sql).iterate())
      for (const [id] of text.matchAll(ID)) named.add(id.toLowerCase());
  const to = NodePath.join(target, "attachments");
  NodeFS.mkdirSync(to, { mode: 0o700 });
  for (const entry of NodeFS.readdirSync(from, { withFileTypes: true })) {
    if (!entry.isFile() || !named.has(entry.name.split(".")[0].toLowerCase())) {
      counts.left++;
      continue;
    }
    const copy = NodePath.join(to, entry.name);
    NodeFS.copyFileSync(NodePath.join(from, entry.name), copy, NodeFS.constants.COPYFILE_EXCL);
    counts.bytes += NodeFS.statSync(copy).size;
    counts.files++;
  }
  return counts;
}

export function prepare(from, to) {
  const { source, target } = places(from, to);
  const file = NodePath.join(source, DATABASE);
  const read = (name) => {
    const path = NodePath.join(source, name);
    return about(path, true)?.isFile() ? NodeFS.readFileSync(path, "utf8") : undefined;
  };
  const settings = trialSettings(read("settings.json") ?? "{}", source, target);
  const opened = openSource(file);
  const made = [];
  const parents = [];
  let copy;
  try {
    const { version } = opened.source
      .prepare("SELECT max(migration_id) AS version FROM effect_sql_migrations")
      .get();
    if (version !== KNOWN_MIGRATION)
      refuse(
        `The database is at version ${version}, and the Rust server knows only ${KNOWN_MIGRATION}.`,
      );
    const missing = above(NodePath.dirname(target)).filter((path) => !about(path));
    for (const path of missing.toReversed()) {
      NodeFS.mkdirSync(path);
      parents.unshift(path);
    }
    NodeFS.mkdirSync(target, { mode: 0o700 });
    made.push(target);
    const half = NodePath.join(target, HALF);
    // One reading of the original, so the copy is of one moment even while a server writes.
    opened.source.prepare("VACUUM INTO ?").run(half);
    opened.check();
    copy = new NodeSqlite.DatabaseSync(half);
    // What is deleted here is also wiped from the file.
    copy.exec("PRAGMA secure_delete = ON; PRAGMA foreign_keys = OFF;");
    const counts = quiet(copy);
    const laptop = moveMyLaptop(copy, source, target, made);
    const attachments = copyAttachments(copy, source, target);
    const { quick_check: health } = copy.prepare("PRAGMA quick_check(1)").get();
    if (health !== "ok") refuse("The copy of the database is damaged. Run this again.");
    const threads = copy
      .prepare(`SELECT count(*) AS count FROM ${V2}threads WHERE deleted_at IS NULL`)
      .get().count;
    const projects = copy
      .prepare("SELECT count(*) AS count FROM projection_projects WHERE deleted_at IS NULL")
      .get().count;
    copy.close();
    copy = undefined;
    const write = (name, text) =>
      NodeFS.writeFileSync(NodePath.join(target, name), text, { flag: "wx", mode: 0o600 });
    write("settings.json", `${JSON.stringify(settings.settings, null, 2)}\n`);
    const keys = read("keybindings.json");
    if (keys !== undefined) write("keybindings.json", keys);
    write("earlier-scratch-folders", laptop.join("\n"));
    NodeFS.renameSync(half, NodePath.join(target, DATABASE));
    return { target, counts, attachments, threads, projects, settings };
  } catch (error) {
    try {
      copy?.close();
    } catch {
      // The first problem is the one to tell.
    }
    // Only what was made here, so that nobody starts a half copy.
    for (const path of made) NodeFS.rmSync(path, { recursive: true, force: true });
    for (const path of parents) if (NodeFS.readdirSync(path).length === 0) NodeFS.rmdirSync(path);
    throw error;
  } finally {
    opened.source.close();
  }
}

function report({ target, counts, attachments, threads, projects, settings }) {
  const lines = [
    `The copy is ready: ${target}`,
    `  ${threads} threads and ${projects} projects, ${attachments.files} attachments (${Math.ceil(attachments.bytes / 1e6)} MB), ${attachments.left} files that no thread needs left out`,
    "Changed in the copy, and only there:",
    ...counts.map(([what, count]) => `  ${count} ${what}`),
    `  ${settings.count} keys or tokens in the settings, left out`,
  ];
  if (settings.accounts.size)
    lines.push(`Sign in again or enter the key again for: ${[...settings.accounts].join(", ")}`);
  lines.push(
    "The projects are the real folders. An agent in the trial can change them. Read REAL-DATA.md first.",
    "Start: slop-factory.exe --data-dir <that folder>",
  );
  return lines.join("\n");
}

if (import.meta.main) {
  const paths = process.argv.slice(2);
  if (paths.length !== 2 || paths.some((path) => path.startsWith("-"))) {
    console.error("node prepare-trial.mjs <data folder> <new folder>");
    process.exit(2);
  }
  try {
    console.log(report(prepare(...paths)));
  } catch (error) {
    // Other errors can repeat a path or a line of SQL, but never what is in the data.
    console.error(error instanceof Refusal ? error.message : `It did not work: ${error.message}`);
    console.error("Nothing in the original was changed.");
    process.exit(1);
  }
}
