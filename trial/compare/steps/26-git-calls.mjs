// Commit, push, pull and removing a worktree. No button of the app does the first three, so they are
// asked for over the WebSocket, with the same words for both servers.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { connect } from "../../../rust/standins/client.mjs";
import { SIDES } from "../stage.mjs";

export const options = { alone: true, servers: true };
export default async ({ it, log }) => {
  const cookie = (await it.context.cookies()).find(({ name }) => name.startsWith("t3_session"));
  const client = await connect(SIDES[it.side].server, `${cookie.name}=${cookie.value}`);
  // In a folder that Git leaves out, because Rust refuses folders outside the projects.
  const folder = NodePath.join(it.project, "node_modules/calls");
  const remote = `${folder}.git`;
  const run = (cwd, ...args) => {
    const done = NodeChildProcess.spawnSync("git", args, { cwd, encoding: "utf8" });
    return `${done.stdout}${done.stderr}`.trim();
  };
  const git = (...args) => run(folder, ...args);
  const write = (name, text) => NodeFS.writeFileSync(NodePath.join(folder, name), text);
  NodeFS.mkdirSync(folder, { recursive: true });
  git("init", "-q", "-b", "main");
  for (const [name, value] of [
    ["name", "Test"],
    ["email", "test@example.com"],
  ])
    git("config", `user.${name}`, value);
  write("a.txt", "a\n");
  git("add", "-A");
  git("commit", "-qm", "first");
  const tidy = (value) =>
    JSON.stringify(value)
      .replaceAll(NodePath.dirname(folder), "WORK")
      .replaceAll(it.home, "HOME")
      .replaceAll(/\b[0-9a-f]{40}\b/g, "COMMIT")
      .replaceAll(/\b[0-9a-f]{7,8}\b/g, "SHORT");
  const call = async (name, tag, payload) => {
    const events = [];
    const answer = await client
      .call(tag, { cwd: folder, ...payload }, (event) => events.push(event))
      .then((value) => ({ value }))
      .catch((error) => ({ error: error.message }));
    if (events.length) log(`${name}: ${events.map(({ kind }) => kind).join(" ")}`);
    log(`${name}: ${tidy(events.at(-1) ?? answer)}${answer.error ? tidy(answer) : ""}`);
  };
  const act = (name, action, more) =>
    call(name, "git.runStackedAction", { actionId: crypto.randomUUID(), action, ...more });
  await act("push without a remote", "push");
  await call("pull without an upstream", "vcs.pull", {});
  run(it.project, "init", "-q", "--bare", "-b", "main", remote);
  git("remote", "add", "origin", remote);
  await act("push", "push");
  await act("push again", "push");
  write("b.txt", "b\n");
  write("c.txt", "c\n");
  await act("commit with words", "commit", {
    commitMessage: "Add b\n\nand why",
    filePaths: ["b.txt"],
  });
  await act("commit and push", "commit_push", {});
  await act("nothing to commit", "commit", { commitMessage: "x" });
  await act("wrong branch", "commit", { expectedBranch: "other", commitMessage: "x" });
  write("d.txt", "d\n");
  await act("on a new branch", "commit_push", { featureBranch: true });
  log(git("log", "--all", "--format=%s|%b|%an|%D"));
  git("switch", "-q", "main");
  await call("pull with nothing new", "vcs.pull", {});
  const twin = `${folder}-twin`;
  run(it.project, "clone", "-q", remote, twin);
  for (const [name, value] of [
    ["name", "Test"],
    ["email", "test@example.com"],
  ])
    run(twin, "config", `user.${name}`, value);
  run(twin, "commit", "-q", "--allow-empty", "-m", "from elsewhere");
  run(twin, "push", "-q");
  await call("pull", "vcs.pull", {});
  run(twin, "commit", "-q", "--allow-empty", "-m", "elsewhere again");
  run(twin, "push", "-q");
  git("commit", "-q", "--allow-empty", "-m", "here too");
  await call("pull when both moved", "vcs.pull", {});
  await act("push when both moved", "push");
  const tree = `${folder}-tree`;
  git("worktree", "add", "-q", "-b", "side", tree);
  NodeFS.writeFileSync(NodePath.join(tree, "new.txt"), "new\n");
  await call("worktree with changes", "vcs.removeWorktree", { path: tree });
  await call("worktree by force", "vcs.removeWorktree", { path: tree, force: true });
  await call("worktree that is gone", "vcs.removeWorktree", { path: tree });
  await call("the folder itself", "vcs.removeWorktree", { path: folder, force: true });
  log(
    "folders:",
    [folder, tree].map((path) => NodeFS.existsSync(path)),
  );
  log(git("branch", "--list"));
  client.close();
};
