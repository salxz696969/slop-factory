import * as NodeServices from "@effect/platform-node/NodeServices";
import { assert, it } from "@effect/vitest";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";

import * as ServerConfig from "../config.ts";
import * as IdeaBox from "./IdeaBox.ts";

const layer = IdeaBox.layer.pipe(
  Layer.provideMerge(ServerConfig.layerTest(process.cwd(), { prefix: "idea-box-test-" })),
  Layer.provideMerge(NodeServices.layer),
);

const setup = Effect.gen(function* () {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const { stateDir } = yield* ServerConfig.ServerConfig;
  yield* fs.makeDirectory(stateDir, { recursive: true });
  const file = path.join(stateDir, "ideas.md");
  yield* fs.remove(file, { force: true, recursive: true });
  return { fs, file, box: yield* IdeaBox.IdeaBox };
});

it.layer(layer)("IdeaBox", (it) => {
  it.effect("keeps every idea when many are saved at once, whatever they contain", () =>
    Effect.gen(function* () {
      const { box } = yield* setup;
      const texts = [
        "one\n\n- [ ] looks like another idea\n_2026-01-01 10:00_",
        "two\r\nlines",
        ...Array.from({ length: 20 }, (_, index) => `idea ${index}`),
      ];
      yield* Effect.forEach(texts, (text) => box.add({ text, where: "demo" }), {
        concurrency: "unbounded",
      });
      const saved = yield* box.list;
      assert.sameMembers(
        saved.map((idea) => idea.text),
        texts.map((text) => text.replace("\r\n", "\n")),
      );
      assert.isTrue(saved.every((idea) => !idea.done && idea.written?.endsWith(", in demo")));
    }),
  );

  it.effect("changes one idea and leaves everything else in the file alone", () =>
    Effect.gen(function* () {
      const { fs, file, box } = yield* setup;
      const before = "My notes\r\n\r\n- [ ] first\r\n  more\r\n\r\n";
      const after = "\n## Later\n- [X] by an agent\n* a plain point";
      yield* fs.writeFileString(file, `${before}- [ ] second\n${after}`);
      const [first, second] = yield* box.list;
      assert.strictEqual(first?.text, "first\nmore");
      yield* box.setDone(second!.source, true);
      assert.strictEqual(yield* fs.readFileString(file), `${before}- [x] second\n${after}`);

      // The page still shows the old line, so its request must not touch another idea.
      yield* box.remove(second!.source);
      assert.strictEqual(yield* fs.readFileString(file), `${before}- [x] second\n${after}`);

      yield* box.remove("- [x] second\n");
      assert.strictEqual(yield* fs.readFileString(file), `${before}${after}`);

      yield* box.add({ text: "third" });
      assert.isTrue((yield* fs.readFileString(file)).startsWith(`${before}${after}\n- [ ] third`));
    }),
  );

  it.effect("fails instead of replacing a file it cannot read", () =>
    Effect.gen(function* () {
      const { fs, file, box } = yield* setup;
      yield* fs.makeDirectory(file);
      const error = yield* Effect.flip(box.add({ text: "lost?" }));
      assert.strictEqual(error.operation, "read");
    }),
  );
});
