// Compares the changes of every range of turns of some threads. See ask.mjs for what must run.
//   node bench/check-turn-changes.mjs <folder with userdata> <thread> [more threads]
import { both, connect, issueToken, ports } from "./ask.mjs";

const [folder, ...threads] = process.argv.slice(2);
const servers = await both(folder);
const ignore = (answer) => {
  delete answer.error?.cause;
  if (answer.defect) answer.defect = true;
  return answer;
};
const results = [];
let shown = 0;
const ask = async (method, payload) => {
  const result = await servers.compare(`orchestration.${method}`, payload, ignore);
  shown += (result.left.ok?.diff ?? "").length;
  results.push(result.same);
};
for (const threadId of threads) {
  for (let to = 0; to <= 6; to += 1) {
    await ask("getFullThreadDiff", { threadId, toTurnCount: to });
    for (let from = 0; from <= to; from += 1) {
      const turns = { threadId, fromTurnCount: from, toTurnCount: to };
      await ask("getTurnDiff", turns);
      await ask("getTurnDiff", { ...turns, ignoreWhitespace: false });
    }
  }
}
const turns = { threadId: threads[0], fromTurnCount: 2, toTurnCount: 1 };
await ask("getTurnDiff", turns);
await ask("getTurnDiff", { ...turns, toTurnCount: -1 });
await ask("getTurnDiff", { ...turns, toTurnCount: 2.5 });
await ask("getTurnDiff", { ...turns, threadId: "unknown", toTurnCount: 3 });
await ask("getFullThreadDiff", { threadId: "unknown", toTurnCount: 0 });
servers.close();

const outsider = issueToken(folder, "access:read");
for (const port of Object.values(ports(folder))) {
  const server = await connect(port, outsider);
  const { error } = await server.call("orchestration.getTurnDiff", { ...turns, toTurnCount: 3 });
  results.push(error?._tag === "EnvironmentAuthorizationError");
  server.close();
}
console.log(`${results.filter(Boolean).length} of ${results.length} right, ${shown} letters shown`);
process.exit(results.every(Boolean) ? 0 : 1);
