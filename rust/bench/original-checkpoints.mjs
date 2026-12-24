// The original's checkpoint code on its own. Reads one request a line, writes one answer a line.
// check-checkpoints.mjs sends the same requests to this and to the Rust code.
import * as NodeModule from "node:module";
import * as NodePath from "node:path";
import * as NodeReadline from "node:readline";
import * as NodeURL from "node:url";

const server = NodePath.resolve(import.meta.dirname, "../../apps/server");
const { resolve } = NodeModule.createRequire(NodePath.join(server, "package.json"));
const load = (name) =>
  import(
    NodeURL.pathToFileURL(name.startsWith("src/") ? NodePath.join(server, name) : resolve(name))
      .href
  );
const [Effect, Layer, ManagedRuntime, NodeCrypto, NodeServices, Store, Registry, Process, Config] =
  await Promise.all(
    [
      "effect/Effect",
      "effect/Layer",
      "effect/ManagedRuntime",
      "@effect/platform-node/NodeCrypto",
      "@effect/platform-node/NodeServices",
      "src/checkpointing/CheckpointStore.ts",
      "src/vcs/VcsDriverRegistry.ts",
      "src/vcs/VcsProcess.ts",
      "src/config.ts",
    ].map(load),
  );
const { isGitImport, parseTurnDiffFilesFromNumstat } = await load("src/checkpointing/Diffs.ts");

const node = Layer.mergeAll(NodeServices.layer, NodeCrypto.layer);
const git = Process.layer.pipe(Layer.provide(node));
const registry = Registry.layer.pipe(Layer.provide(git));
const layer = Store.layer.pipe(
  Layer.provideMerge(registry),
  Layer.provideMerge(git),
  Layer.provideMerge(Config.ServerConfig.layerTest(process.cwd(), { prefix: "t3-original-" })),
  Layer.provideMerge(node),
);
const runtime = ManagedRuntime.make(layer);

const work = ({ op, cwd, from, to }) =>
  Effect.gen(function* () {
    const store = yield* Store.CheckpointStore;
    if (op === "capture") {
      const range = yield* store.captureCheckpoint({
        cwd,
        checkpointRef: to,
        ...(from ? { previousCheckpointRef: from } : {}),
      });
      if (range === null || range.unchanged) return { ok: { files: [] } };
      const refs = { cwd, fromCheckpointRef: from, toCheckpointRef: to, range };
      const [numstat, authored] = yield* Effect.all([
        store.diffCheckpoints({
          ...refs,
          fallbackFromToHead: false,
          ignoreWhitespace: false,
          format: "numstat",
        }),
        store.listAuthoredPaths(refs),
      ]);
      const files = parseTurnDiffFilesFromNumstat(numstat).filter(
        (file) => !isGitImport(file, authored),
      );
      return {
        ok: {
          files: files.map(({ path, additions, deletions }) => ({
            path,
            kind: "modified",
            additions,
            deletions,
          })),
        },
      };
    }
    const back = yield* store.restoreCheckpoint({ cwd, checkpointRef: to });
    return back ? { ok: {} } : { error: "no such checkpoint" };
  }).pipe(Effect.catch((cause) => Effect.succeed({ error: String(cause.message ?? cause) })));

for await (const line of NodeReadline.createInterface({ input: process.stdin })) {
  console.log(JSON.stringify(await runtime.runPromise(work(JSON.parse(line)))));
}
await runtime.dispose();
