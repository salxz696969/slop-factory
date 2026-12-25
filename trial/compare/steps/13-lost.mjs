// Claude no longer has a conversation, for example because its files were cleaned up.
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

export const options = { alone: true };
export default async ({ it, look, send, done, store, sleep, restart, pickModel }) => {
  await pickModel("Claude", /Sonnet 5.6/);
  await send("use tools");
  await done();
  const projects = NodePath.join(NodeOS.homedir(), ".claude/projects");
  await restart("SIGTERM");
  for (const folder of NodeFS.readdirSync(projects).filter((name) => name.includes(`-${it.side}-`)))
    NodeFS.rmSync(NodePath.join(projects, folder), { recursive: true });
  await sleep(1000);
  await send("do you remember");
  await done();
  await look("conversation-lost");
  store("lost");
};
