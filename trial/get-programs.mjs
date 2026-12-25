// Fetches the three Windows programs from their branches into trial/programs, checks them and unpacks
// them, so that measure.mjs finds them. Needs Git and, for Electron, about 1 GB of space.
//   node trial/get-programs.mjs [rust] [electron] [rust-only]
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

const repo = NodePath.resolve(import.meta.dirname, "..");
const programs = NodePath.join(repo, "trial/programs");
const BRANCHES = {
  rust: { branch: "cloud/rust-build", from: "COMMIT.txt", file: "slop-factory-server.exe" },
  electron: { branch: "cloud/electron-build", from: "COMMIT.txt" },
  "rust-only": { branch: "cloud/rust-full-build", from: "VERSION.txt", file: "slop-factory.exe" },
};

const git = (...args) =>
  NodeChildProcess.execFileSync("git", ["-C", repo, ...args], { maxBuffer: 1024 ** 3 });
const hash = (file) =>
  NodeCrypto.createHash("sha256").update(NodeFS.readFileSync(file)).digest("hex");
const first = (pattern, text) => pattern.exec(text)?.[0];

function get(name) {
  const { branch, from, file } = BRANCHES[name];
  git("fetch", "--quiet", "--depth", "1", "origin", branch);
  const commit = git("rev-parse", "FETCH_HEAD").toString().trim();
  const show = (path) => git("show", `${commit}:${path}`);
  const names = git("ls-tree", "--name-only", commit).toString().split("\n");
  const folder = NodePath.join(programs, name);
  const fresh = `${folder}.new`;
  NodeFS.rmSync(fresh, { recursive: true, force: true });
  NodeFS.mkdirSync(fresh, { recursive: true });
  if (file) {
    NodeFS.writeFileSync(NodePath.join(fresh, file), show(file));
    const sums = names.includes(`${file}.sha256`) ? show(`${file}.sha256`) : show(from);
    if (hash(NodePath.join(fresh, file)) !== first(/\b[0-9a-f]{64}\b/, sums.toString()))
      throw new Error(`${file} is damaged.`);
  } else {
    const zip = NodePath.join(fresh, "app.zip");
    const parts = names.filter((part) => /\.zip\.\d\d$/.test(part)).toSorted();
    for (const part of parts) NodeFS.appendFileSync(zip, show(part));
    const sum = names.find((part) => part.endsWith(".zip.sha256"));
    if (hash(zip) !== show(sum).toString().trim()) throw new Error("The zip is damaged.");
    // Windows has a tar that reads zip files. The one of Linux does not.
    // oxlint-disable-next-line t3code/no-global-process-runtime -- A standalone script has no Effect runtime.
    if (NodeOS.platform() === "win32")
      NodeChildProcess.execFileSync(
        NodePath.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe"),
        ["-xf", zip, "-C", fresh],
      );
    else NodeChildProcess.execFileSync("unzip", ["-q", zip, "-d", fresh]);
    NodeFS.rmSync(zip);
    const [inside] = NodeFS.readdirSync(fresh);
    for (const entry of NodeFS.readdirSync(NodePath.join(fresh, inside)))
      NodeFS.renameSync(NodePath.join(fresh, inside, entry), NodePath.join(fresh, entry));
    NodeFS.rmdirSync(NodePath.join(fresh, inside));
  }
  NodeFS.writeFileSync(NodePath.join(fresh, from), show(from));
  NodeFS.rmSync(folder, { recursive: true, force: true });
  NodeFS.renameSync(fresh, folder);
  console.log(`${name}: ${first(/\b[0-9a-f]{40}\b/, show(from).toString())}`);
}

const asked = process.argv.slice(2);
for (const name of asked.length ? asked : Object.keys(BRANCHES)) {
  if (!BRANCHES[name]) throw new Error(`Unknown program: ${name}`);
  get(name);
}
