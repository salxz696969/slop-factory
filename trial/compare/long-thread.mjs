// Makes one long thread: many short turns with the stand-in of Claude.
//   node long-thread.mjs <port> <cookie> <statev2.sqlite> <project folder> [turns]
import * as NodeCrypto from "node:crypto";
import * as NodeSqlite from "node:sqlite";
import { connect } from "../../rust/standins/client.mjs";

const [port, cookie, database, folder, turns = "45"] = process.argv.slice(2);
const db = new NodeSqlite.DatabaseSync(database, { readOnly: true, timeout: 5000 });
const client = await connect(port, cookie);
const { project_id: projectId } = db
  .prepare("SELECT project_id FROM projection_projects WHERE workspace_root = ?")
  .get(folder);
const threadId = NodeCrypto.randomUUID();
const modelSelection = { instanceId: "claudeAgent", model: "claude-sonnet-5-6" };
const uuid = () => NodeCrypto.randomUUID();
for (let turn = 1; turn <= Number(turns); turn += 1) {
  const text = turn % 9 === 0 ? `Step ${turn}: use tools` : `Step ${turn}: stream 90 1`;
  if (turn === 1)
    await client.call("orchestration.launchThread", {
      commandId: uuid(),
      creationSource: "web",
      threadId,
      projectId,
      title: "A long talk",
      generateTitle: false,
      modelSelection,
      runtimeMode: "full-access",
      interactionMode: "default",
      workspaceStrategy: { type: "root" },
      initialMessage: { messageId: uuid(), text, attachments: [] },
    });
  else
    await client.call("orchestration.dispatchCommand", {
      commandId: uuid(),
      threadId,
      type: "message.dispatch",
      createdBy: "user",
      creationSource: "web",
      messageId: uuid(),
      text,
      attachments: [],
      titleSeed: text,
      modelSelection,
      dispatchMode: { type: "start_immediately" },
      deliveryIntent: "auto",
    });
  for (const end = Date.now() + 20_000; ;) {
    const runs = db
      .prepare(
        "SELECT status FROM orchestration_v2_projection_runs WHERE thread_id = ? ORDER BY ordinal",
      )
      .all(threadId);
    if (runs.length === turn && runs.at(-1).status === "completed") break;
    if (Date.now() > end) throw new Error(`turn ${turn}: ${JSON.stringify(runs.at(-1))}`);
    await new Promise((resolve) => setTimeout(resolve, 30));
  }
}
client.close();
