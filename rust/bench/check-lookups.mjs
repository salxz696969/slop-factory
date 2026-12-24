// Asks both servers small questions about threads. See ask.mjs for what must run.
import { both } from "./ask.mjs";

const folder = process.argv[2];
const servers = await both(folder);
const shell = await servers.typescript.call("orchestration.subscribeShell", {}, 1500);
const threads = shell.values[0].snapshot.threads;
const ids = threads.map((thread) => thread.id);
// `pullRequests` and the project's repository are read from GitHub and Git, not from the data.
const ignore = (answer) => {
  for (const project of answer.ok?.projects ?? []) delete project.repositoryIdentity;
  delete answer.error?.cause;
  if (answer.defect) answer.defect = true;
  return answer;
};
const ask = (method, payload) => servers.compare(`orchestration.${method}`, payload, ignore);
const later = "2099-01-01T00:00:00.000Z";
const results = [
  await ask("getThreadTitles", { threadIds: [...ids, "unknown"] }),
  await ask("getThreadTitles", { threadIds: [] }),
  await ask("getThreadTitles", { threadIds: [5] }),
  await ask("getThreadTitles", {}),
  await ask("getThreadLinkMetadata", { threadIds: ids }),
  await ask("getThreadFamily", { threadId: ids[1] }),
  await ask("getThreadFamily", { threadId: "unknown" }),
  await ask("getArchivedShellSnapshot", {}),
  await ask("getOlderSettledThreads", { before: { settledAt: later }, limit: 0 }),
  await ask("getOlderSettledThreads", { before: { settledAt: later }, limit: 50 }),
  await ask("getOlderSettledThreads", { before: { settledAt: later }, limit: 60 }),
  await ask("getOlderSettledThreads", {
    before: { settledAt: later },
    limit: 5,
    projectIds: ["unknown"],
  }),
];
const settled = threads.filter((thread) => thread.settledAt !== null);
for (const { settledAt, id } of settled.slice(0, 3)) {
  results.push(await ask("getOlderSettledThreads", { before: { settledAt }, limit: 2 }));
  results.push(
    await ask("getOlderSettledThreads", { before: { settledAt, threadId: id }, limit: 2 }),
  );
}
const folders = new Set(threads.flatMap((thread) => thread.worktreePath ?? []));
for (const worktreePath of [...folders, "/", "/unknown", "  "])
  results.push(await ask("getWorktreeThreadIds", { worktreePath }));
servers.close();
process.exit(results.every((result) => result.same) ? 0 : 1);
