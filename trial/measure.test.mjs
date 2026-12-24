import * as NodeAssert from "node:assert/strict";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeTest from "node:test";
import * as NodeTimersPromises from "node:timers/promises";
import * as NodeSqlite from "node:sqlite";
import {
  assertMemory,
  classifySamples,
  copyDatabase,
  makeEveryday,
  markdown,
  moveHome,
  parseArgs,
  quoteWindows,
  roundOrder,
  safePath,
  saveReport,
  statistics,
  Supervisor,
  validatePorts,
} from "./measure.mjs";

const assert = NodeAssert.default;
const test = NodeTest.default;
const sleep = NodeTimersPromises.setTimeout;
// oxlint-disable-next-line t3code/no-global-process-runtime -- a plain script without Effect
const windows = NodeOS.platform() === "win32";
const { DatabaseSync } = NodeSqlite;

test("default, quick and self-check run counts", () => {
  assert.equal(parseArgs([]).runs, 5);
  assert.equal(parseArgs(["--quick"]).runs, 1);
  assert.equal(parseArgs(["--quick", "--runs", "3"]).runs, 3);
  assert.equal(parseArgs(["--self-check", "--version", "rust"]).runs, 2);
  assert.throws(() => parseArgs(["--self-check"]), /exactly one/);
  assert.throws(() => parseArgs(["--runs", "0"]), /run count/);
  assert.throws(() => parseArgs(["--data", "--quick"]), /missing value/);
});

test("protected path components are rejected even before normalization", () => {
  for (const name of [".t3", ".T3", ".slop-factory-dev", ".SLOP-FACTORY-DEV", ".t3. "]) {
    for (const suffix of ["", "/userdata", "/../safe"]) {
      assert.throws(() => safePath(NodePath.join(NodeOS.tmpdir(), name) + suffix), /Protected/);
    }
  }
  assert.doesNotThrow(() => safePath(NodePath.join(NodeOS.tmpdir(), ".t3-trial", "new")));
});

test("resolved directory links cannot bypass the protected path check", () => {
  const root = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "measure-path-test-"));
  try {
    const protectedFolder = NodePath.join(root, ".t3");
    NodeFS.mkdirSync(protectedFolder);
    const alias = NodePath.join(root, "alias");
    NodeFS.symlinkSync(protectedFolder, alias, windows ? "junction" : "dir");
    assert.throws(() => safePath(NodePath.join(alias, "new")), /Protected/);
  } finally {
    NodeFS.rmSync(root, { recursive: true, force: true });
  }
});

test("statistics exclude absent values and include range and count", () => {
  assert.deepEqual(statistics([5, null, 1, 3, undefined]), { n: 3, median: 3, min: 1, max: 5 });
  assert.deepEqual(statistics([10, 2]), { n: 2, median: 6, min: 2, max: 10 });
  assert.equal(statistics([null, undefined, NaN]), null);
});

test("each version occupies every position in the first four rounds", () => {
  const versions = ["typescript", "rust", "electron", "rust-only"];
  for (let position = 0; position < versions.length; position++) {
    assert.deepEqual(
      new Set(versions.map((_, round) => roundOrder(versions, round)[position])),
      new Set(versions),
    );
  }
  assert.deepEqual(roundOrder(versions, 4), versions.toReversed());
  assert.deepEqual(versions, ["typescript", "rust", "electron", "rust-only"]);
});

test("Windows command line quoting preserves quotes, whitespace and final backslashes", () => {
  assert.equal(quoteWindows(""), '""');
  assert.equal(quoteWindows("a b"), '"a b"');
  assert.equal(quoteWindows('a"b'), '"a\\"b"');
  assert.equal(quoteWindows("C:\\path with space\\"), '"C:\\path with space\\\\"');
});

test("only trial ports are allowed", () => {
  assert.doesNotThrow(() => validatePorts({ server: 15000, web: 15999 }));
  for (const port of [5733, 13773, 5833, 13873, 16000, 15000.5, "15000"])
    assert.throws(() => validatePorts({ server: port }));
});

test("memory thresholds reject strictly below the limit", () => {
  for (const limit of [1, 2.5]) {
    assert.doesNotThrow(() => assertMemory(limit, limit * 1024 ** 3));
    assert.throws(() => assertMemory(limit, limit * 1024 ** 3 - 1), /Free memory below/);
  }
});

test("job descendants retain parent roles after a parent exits; exited counters remain", () => {
  const history = new Map();
  const specs = [
    { id: "server", role: "server" },
    { id: "browser", role: "window" },
  ];
  const row = (pid, parent, started = pid, cpuMs = 10) => ({
    pid,
    parent,
    started,
    cpuMs,
    writeBytes: 20,
    privateBytes: 100,
    workingSet: 200,
  });
  const job = (key, root, rows, total = rows.length) => ({
    key,
    snapshot: { root, rows, active: rows.length, total, cpuMs: 80, writeBytes: 90 },
  });
  const agents = new Set([11]);
  let result = classifySamples(
    [
      job("server", 10, [row(10, 1), row(11, 10), row(12, 11), row(13, 10)]),
      job("browser", 20, [row(20, 1), row(21, 20)]),
    ],
    specs,
    history,
    agents,
    new Set([13]),
  );
  assert.equal(result.groups.agents.count, 2);
  assert.equal(result.groups.shells.count, 1);
  assert.equal(result.groups.window.count, 2);
  result = classifySamples(
    [job("server", 10, [row(12, 11, 12, 15), row(14, 12)], 5)],
    specs,
    history,
    agents,
  );
  assert.equal(result.groups.agents.count, 2);
  assert.equal(result.groups.agents.cpuMs, 35);
  assert.equal(result.groups.server.count, 0);
  assert.equal(result.groups.server.cpuMs, 10);
  assert.equal(result.groups.window.privateBytes, 0);
  assert.equal(result.exact.cpuMs, 80);
});

test("a reused parent PID cannot adopt an older process", () => {
  const history = new Map();
  const specs = [{ id: "server", role: "server" }];
  const row = (pid, parent, started) => ({
    pid,
    parent,
    started,
    privateBytes: 1,
    workingSet: 2,
    cpuMs: 3,
    writeBytes: 4,
  });
  const result = classifySamples(
    [
      {
        key: "server",
        snapshot: {
          root: 1,
          rows: [row(3, 2, 10), row(2, 1, 20)],
          active: 2,
          total: 3,
          cpuMs: 10,
          writeBytes: 10,
        },
      },
    ],
    specs,
    history,
    new Set([2]),
  );
  assert.equal(result.groups.helpers.count, 1);
  assert.equal(result.groups.agents.count, 1);
});

test("report represents unavailable versions without values and reports self-check spread", () => {
  const result = markdown({
    selfCheck: true,
    versions: [
      { id: "rust", label: "Rust", mode: "release", status: "ready", missing: "Writing missing" },
      {
        id: "electron",
        label: "Electron",
        mode: "release",
        status: "not there",
        missing: "Not built",
      },
    ],
    runs: [
      { version: "rust", round: 1, status: "ok", metrics: { serverMs: 10 } },
      { version: "rust", round: 2, status: "ok", metrics: { serverMs: 12 } },
    ],
  });
  assert.match(result, /11 \[10–12\] \(2\) · rust \| not there/);
  assert.match(result, /Writing missing/);
  assert.match(result, /2\.00 \| 18\.2%/);
});

test("SQLite fixture is copied consistently and the source is untouched", async () => {
  const root = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "measure-db-test-"));
  try {
    const source = NodePath.join(root, "source");
    NodeFS.mkdirSync(source);
    const file = NodePath.join(source, "statev2.sqlite");
    const db = new DatabaseSync(file);
    db.exec(
      "PRAGMA journal_mode=WAL; CREATE TABLE fixture (value INTEGER); INSERT INTO fixture VALUES (42);",
    );
    db.close();
    const contents = NodeFS.readFileSync(file);
    const target = NodePath.join(root, "target");
    await copyDatabase(source, target);
    const clone = new DatabaseSync(NodePath.join(target, "statev2.sqlite"));
    assert.equal(clone.prepare("SELECT value FROM fixture").get().value, 42);
    clone.exec("UPDATE fixture SET value=7");
    clone.close();
    assert.deepEqual(NodeFS.readFileSync(file), contents);
    await assert.rejects(copyDatabase(source, target), /fresh/);
  } finally {
    NodeFS.rmSync(root, { recursive: true, force: true });
  }
});

test("a copied database is moved to its new home, also inside JSON", () => {
  const folder = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-move-test-"));
  try {
    const old = NodePath.join(folder, "old");
    const home = NodePath.join(folder, "new");
    const file = NodePath.join(folder, "statev2.sqlite");
    const db = new DatabaseSync(file);
    db.exec("CREATE TABLE projection_projects (workspace_root TEXT, deleted_at TEXT)");
    db.exec("CREATE TABLE events (payload_json TEXT, size INTEGER)");
    db.prepare("INSERT INTO projection_projects VALUES (?, NULL)").run(
      NodePath.join(old, "scratch"),
    );
    db.prepare("INSERT INTO events VALUES (?, 7)").run(
      JSON.stringify({ cwd: NodePath.join(old, "scratch", "a"), other: "kept" }),
    );
    db.close();
    moveHome(folder, home);
    const moved = new DatabaseSync(file, { readOnly: true });
    const project = moved.prepare("SELECT workspace_root FROM projection_projects").get();
    const event = moved.prepare("SELECT payload_json, size FROM events").get();
    moved.close();
    assert.equal(project.workspace_root, NodePath.join(home, "scratch"));
    assert.deepEqual(JSON.parse(event.payload_json), {
      cwd: NodePath.join(home, "scratch", "a"),
      other: "kept",
    });
    assert.equal(event.size, 7);
  } finally {
    NodeFS.rmSync(folder, { recursive: true, force: true });
  }
});

test("made-up threads look like a day-old everyday database", () => {
  const folder = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-everyday-test-"));
  try {
    const file = NodePath.join(folder, "statev2.sqlite");
    const db = new DatabaseSync(file);
    db.exec(
      "CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, payload_json TEXT, at TEXT)",
    );
    const insert = db.prepare(
      "INSERT INTO orchestration_v2_projection_threads VALUES (?, '{}', ?)",
    );
    for (const id of ["bench-long", "bench-19", "bench-20", "other"])
      insert.run(id, "2026-10-01T06:40:51.309Z");
    db.close();
    makeEveryday(folder, Date.parse("2026-12-25T10:00:00.000Z"));
    const made = new DatabaseSync(file, { readOnly: true });
    const rows = made.prepare("SELECT * FROM orchestration_v2_projection_threads").all();
    made.close();
    assert.ok(rows.every((row) => row.at === "2026-12-24T06:40:51.309Z"));
    assert.deepEqual(
      rows.filter((row) => row.payload_json !== "{}").map((row) => row.thread_id),
      ["bench-20"],
    );
  } finally {
    NodeFS.rmSync(folder, { recursive: true, force: true });
  }
});

test("incremental report preserves earlier raw samples and rewrites valid JSON", () => {
  const root = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "measure-output-test-"));
  try {
    const sampleFile = NodePath.join(root, "samples.json");
    NodeFS.writeFileSync(sampleFile, JSON.stringify([{ atMs: 0 }, { atMs: 1000 }]));
    const report = {
      versions: [],
      runs: [{ version: "rust", round: 1, status: "ok", sampleFile }],
    };
    saveReport(report, root);
    report.runs.push({ version: "rust", round: 2, status: "ok", samples: [{ atMs: 0 }] });
    saveReport(report, root);
    const saved = JSON.parse(NodeFS.readFileSync(NodePath.join(root, "measure.json"), "utf8"));
    assert.deepEqual(
      saved.runs.map((run) => run.samples),
      [[{ atMs: 0 }, { atMs: 1000 }], [{ atMs: 0 }]],
    );
    assert.equal("sampleFile" in saved.runs[0], false);
  } finally {
    NodeFS.rmSync(root, { recursive: true, force: true });
  }
});

test(
  "Windows supervisor keeps a child after its parent exits and ends its own job",
  {
    skip: !windows || NodeOS.freemem() < 2.5 * 1024 ** 3,
  },
  async (t) => {
    const root = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "measure-job-test-"));
    const system = process.env.SystemRoot ?? "C:\\Windows";
    let supervisor;
    let descendant;
    try {
      try {
        supervisor = new Supervisor({
          SystemRoot: system,
          WINDIR: system,
          PATH: NodePath.dirname(process.execPath) + ";" + NodePath.join(system, "System32"),
          TEMP: root,
          TMP: root,
          USERPROFILE: root,
          HOME: root,
        });
      } catch (error) {
        if (error.code !== "EPERM") throw error;
        t.skip("Process creation blocked by sandbox (EPERM)");
        return;
      }
      await supervisor.start(
        {
          id: "test",
          program: process.execPath,
          args: [
            "-e",
            "const p=require('node:child_process').spawn(process.execPath,['-e','setTimeout(()=>{},30000)'],{stdio:'ignore',detached:true});p.unref();setTimeout(()=>{},600)",
          ],
        },
        root,
      );
      for (let attempt = 0; attempt < 30; attempt++) {
        const { jobs } = await supervisor.call("sample");
        const snapshot = jobs[0].snapshot;
        const child = snapshot.rows.find(
          (row) => row.pid !== snapshot.root && row.parent === snapshot.root,
        );
        if (child && !snapshot.rows.some((row) => row.pid === snapshot.root)) {
          descendant = child.pid;
          assert.ok(snapshot.total >= 2);
          assert.ok(child.workingSet > 0);
          assert.ok(child.privateBytes > 0);
          break;
        }
        await sleep(100);
      }
      assert.ok(descendant, "child still belongs to job after its parent exits");
      await supervisor.call("stop");
      assert.equal((await supervisor.call("sample")).jobs.length, 0);
      assert.throws(() => process.kill(descendant, 0), /ESRCH/);
    } finally {
      await supervisor?.close();
      NodeFS.rmSync(root, { recursive: true, force: true });
    }
  },
);
