// Takes snapshots of random work and goes back to them, with the original and with the Rust code.
//   node bench/check-checkpoints.mjs [first seed] [seeds]
// Both work on their own copy of a repository. After each step the answers, the snapshots and
// everything in the folders must be the same.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeReadline from "node:readline";
import { differences } from "./ask.mjs";

const [first = "1", seeds = "12"] = process.argv.slice(2);
const root = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-checkpoints-"));
const rust = NodePath.resolve(import.meta.dirname, "..");

function driver(command, args, prefix) {
  const child = NodeChildProcess.spawn(command, args, {
    cwd: rust,
    stdio: ["pipe", "pipe", "ignore"],
  });
  const waiting = [];
  NodeReadline.createInterface({ input: child.stdout }).on("line", (line) => {
    if (line.startsWith(prefix)) waiting.shift()?.(JSON.parse(line.slice(prefix.length)));
  });
  return {
    ask: (request) =>
      new Promise((resolve) => {
        waiting.push(resolve);
        child.stdin.write(`${JSON.stringify(request)}\n`);
      }),
    end: () => child.stdin.end(),
  };
}
const original = driver(
  process.execPath,
  [NodePath.join(import.meta.dirname, "original-checkpoints.mjs")],
  "",
);
const port = driver(
  "cargo",
  ["test", "answers_requests", "--", "--ignored", "--nocapture"],
  "answer ",
);

const random = (seed) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const NAMES = [
  "a.txt",
  "B.txt",
  "src/one.ts",
  "src/two.ts",
  "src/deep/er/three.ts",
  "with space.md",
  "ünï/日本.txt",
  ":colon.txt",
  "-dash.txt",
  "picture.png",
  "note.pdf",
  'quo"te.txt',
  "tab\tname.txt",
  "out/built.js",
  "secret.env",
  "x.log",
];

/** One random change, as a function that is run in both copies with the same choices. */
function step(pick, number, at) {
  const name = pick(NAMES);
  const text = Array.from({ length: 1 + pick.below(30) }, () => `line ${pick.below(9)}`).join("\n");
  const env = {
    ...process.env,
    GIT_AUTHOR_DATE: `@${at} +0000`,
    GIT_COMMITTER_DATE: `@${at} +0000`,
  };
  const run = (dir, ...args) => {
    const done = NodeChildProcess.spawnSync("git", args, { cwd: dir, env, encoding: "utf8" });
    return done.status === 0;
  };
  const write = (dir, path, content) => {
    const file = NodePath.join(dir, path);
    try {
      NodeFS.mkdirSync(NodePath.dirname(file), { recursive: true });
      if (NodeFS.lstatSync(file, { throwIfNoEntry: false })?.isDirectory()) return;
      NodeFS.writeFileSync(file, content);
    } catch {}
  };
  const branch = `b${pick.below(3)}`;
  const other = pick(NAMES);
  const kinds = {
    write: (dir) => write(dir, name, `${text}\n`),
    again: (dir) => write(dir, name, `${text}\nmore ${number}\n`),
    binary: (dir) => write(dir, name, Buffer.from([0, 1, 2, number % 256, 255])),
    crlf: (dir) => write(dir, name, `${text}\n`.replaceAll("\n", "\r\n")),
    remove: (dir) => NodeFS.rmSync(NodePath.join(dir, name), { force: true, recursive: true }),
    rename: (dir) => {
      const from = NodePath.join(dir, name);
      if (!NodeFS.existsSync(from) || name === other) return;
      write(dir, other, NodeFS.readFileSync(from));
      NodeFS.rmSync(from);
    },
    executable: (dir) => {
      const file = NodePath.join(dir, name);
      if (NodeFS.existsSync(file)) NodeFS.chmodSync(file, 0o755);
    },
    link: (dir) => {
      const file = NodePath.join(dir, `link-${number}.png`);
      NodeFS.symlinkSync("a.txt", file);
    },
    ignore: (dir) => write(dir, ".gitignore", pick.fixed ?? "out/\n*.env\n*.log\n"),
    unignore: (dir) => write(dir, ".gitignore", "*.log\n"),
    stage: (dir) => run(dir, "add", "-A"),
    force: (dir) => run(dir, "add", "-f", "--", `:(literal)${name}`),
    unstage: (dir) => run(dir, "reset", "-q"),
    flag: (dir) => run(dir, "update-index", "--assume-unchanged", "--", name),
    commit: (dir) => run(dir, "add", "-A") && run(dir, "commit", "-qm", `c${number}`),
    branch: (dir) => run(dir, "checkout", "-q", "-b", branch),
    switch: (dir) => run(dir, "checkout", "-q", branch),
    main: (dir) => run(dir, "checkout", "-q", "main"),
    merge: (dir) => run(dir, "merge", "-q", "--no-edit", branch) || run(dir, "merge", "--abort"),
    rebase: (dir) => run(dir, "rebase", "-q", branch) || run(dir, "rebase", "--abort"),
    reset: (dir) => run(dir, "reset", "-q", "--hard", "HEAD~1"),
    detach: (dir) => run(dir, "checkout", "-q", "--detach"),
    stash: (dir) => run(dir, "stash", "-q") && run(dir, "stash", "pop", "-q"),
    embedded: (dir) => {
      write(dir, `inner-${number}/file.txt`, text);
      run(NodePath.join(dir, `inner-${number}`), "init", "-q");
    },
    colleague: (dir) => {
      const clone = `${dir}-colleague`;
      if (!NodeFS.existsSync(clone))
        run(NodePath.dirname(dir), "clone", "-q", `${dir}-origin`, clone);
      write(clone, `theirs-${number}.txt`, text);
      write(clone, "a.txt", `${text}\ntheirs\n`);
      run(clone, "add", "-A");
      run(clone, "commit", "-qm", `their ${number}`);
      run(clone, "push", "-q", "origin", "main");
    },
    pull: (dir) =>
      run(dir, "pull", "-q", "--no-rebase", "--no-edit", "origin", "main") ||
      run(dir, "merge", "--abort"),
    push: (dir) => run(dir, "push", "-q", "origin", "HEAD:main"),
  };
  const kind = pick(Object.keys(kinds));
  return { kind: `${kind} ${name}`, apply: kinds[kind] };
}

const git = (cwd, ...args) =>
  NodeChildProcess.spawnSync("git", args, { cwd, encoding: "latin1" }).stdout;
/** Everything about a folder that going back may change. */
function look(dir, reference) {
  const files = {};
  const walk = (at) => {
    for (const entry of NodeFS.readdirSync(at, { withFileTypes: true })) {
      const path = NodePath.join(at, entry.name);
      if (entry.name === ".git") continue;
      if (entry.isDirectory()) walk(path);
      else if (entry.isSymbolicLink()) files[path.slice(dir.length)] = NodeFS.readlinkSync(path);
      else
        files[path.slice(dir.length)] =
          `${NodeFS.statSync(path).mode & 0o111} ${NodeFS.readFileSync(path, "latin1")}`;
    }
  };
  walk(dir);
  const commit = `${reference}^{commit}`;
  return {
    files,
    status: git(dir, "status", "--porcelain=v2", "--branch", "-z"),
    staged: git(dir, "ls-files", "-s", "-v", "-z"),
    tree: git(dir, "rev-parse", "--verify", "-q", `${reference}^{tree}`),
    parents: git(dir, "log", "--no-walk", "--format=%P", commit).split(" ").length,
    start: git(dir, "rev-parse", "--verify", "-q", `${reference}^2^{tree}`),
    mark: git(dir, "log", "--no-walk", "--format=%B", commit),
    // The original also keeps `t3-checkpoint-indexes` there, only to be faster.
    leftovers: NodeFS.readdirSync(NodePath.join(dir, ".git")).filter(
      (name) => name.startsWith("t3-") && name !== "t3-checkpoint-indexes",
    ),
    refs: git(dir, "for-each-ref", "--format=%(refname)"),
  };
}

let [failed, captures, restores] = [0, 0, 0];
for (let seed = Number(first); seed < Number(first) + Number(seeds); seed += 1) {
  const next = random(seed);
  const pick = (list) => list[Math.floor(next() * list.length)];
  pick.below = (limit) => Math.floor(next() * limit);
  const dirs = ["original", "rust"].map((name) => NodePath.join(root, `${seed}`, name));
  let clock = Math.floor(Date.now() / 1000);
  for (const dir of dirs) {
    NodeFS.mkdirSync(dir, { recursive: true });
    git(NodePath.dirname(dir), "init", "-q", "--bare", "-b", "main", `${dir}-origin`);
    git(dir, "init", "-q", "-b", "main");
    for (const [key, value] of [
      ["user.name", "Tester"],
      ["user.email", "tester@example.invalid"],
      ["core.autocrlf", seed % 4 === 0 ? "input" : "false"],
    ])
      git(dir, "config", key, value);
    git(dir, "remote", "add", "origin", `${dir}-origin`);
  }
  const history = [];
  const base = seed % 5 === 0 ? "/src" : "";
  const show = () => history.slice(-12).join(" | ");
  for (let turn = 0; turn < 7; turn += 1) {
    for (let count = 1 + pick.below(6); count > 0; count -= 1) {
      clock = Math.max(clock, Math.floor(Date.now() / 1000));
      const change = step(pick, history.length, clock);
      history.push(change.kind);
      for (const dir of dirs) change.apply(dir);
    }
    const goBack = turn > 1 && next() < 0.3;
    const to = goBack ? pick.below(turn) : turn;
    const request = {
      op: goBack ? "restore" : "capture",
      to: `refs/t3/test/${to}`,
      ...(goBack || turn === 0 ? {} : { from: `refs/t3/test/${turn - 1}` }),
    };
    for (const dir of dirs) NodeFS.mkdirSync(dir + base, { recursive: true });
    history.push(`${request.op.toUpperCase()} ${to}`);
    const answers = await Promise.all(
      [original, port].map((side, index) => side.ask({ ...request, cwd: dirs[index] + base })),
    );
    if (goBack) restores += 1;
    else captures += 1;
    const [left, right] = answers.map((answer, index) => ({
      answer: answer.error === undefined ? answer : { error: true },
      ...look(dirs[index], request.to),
    }));
    const found = differences(left, right);
    if (found.length > 0) {
      failed += 1;
      console.log(`DIFFERENT seed ${seed}, turn ${turn}: ${show()}`);
      for (const line of found.slice(0, 6)) console.log("   ", line);
      if (answers.some((answer) => answer.error)) console.log("   ", JSON.stringify(answers));
      break;
    }
    if (goBack) {
      // The next snapshot compares with this one, as after a real rewind.
      for (const dir of dirs) git(dir, "update-ref", `refs/t3/test/${turn}`, request.to);
    }
  }
}
original.end();
port.end();
console.log(`${captures} snapshots and ${restores} times back, ${failed} different`);
NodeFS.rmSync(root, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
