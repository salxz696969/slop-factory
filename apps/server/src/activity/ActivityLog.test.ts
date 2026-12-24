import * as NodeServices from "@effect/platform-node/NodeServices";
import { assert, it } from "@effect/vitest";
import { ActivityRequest } from "@t3tools/shared/activityLog";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";

import * as ServerConfig from "../config.ts";
import * as ActivityLog from "./ActivityLog.ts";

const layer = ActivityLog.layer.pipe(
  Layer.provideMerge(ServerConfig.layerTest(process.cwd(), { prefix: "activity-log-test-" })),
  Layer.provideMerge(NodeServices.layer),
);

const at = "2026-12-24T10:00:00.000Z";
const decode = Schema.decodeUnknownEffect(ActivityRequest);

it.layer(layer)("ActivityLog", (it) => {
  it.effect("writes no text, address or secret, even when a client sends one", () =>
    Effect.gen(function* () {
      const request = yield* decode({
        op: "log",
        events: [
          { at, type: "message", model: "opus", account: "Work", text: "SECRET", prompt: "SECRET" },
          { at, type: "site", host: "example.com", url: "https://example.com/?q=SECRET" },
          { at, type: "command", name: "usage.open", keys: "Ctrl+U", value: "SECRET" },
        ],
      });
      assert.strictEqual(request.op, "log");
      if (request.op !== "log") return;
      const log = yield* ActivityLog.ActivityLog;
      yield* log.append(request.events);

      const fs = yield* FileSystem.FileSystem;
      const path = yield* Path.Path;
      const { stateDir } = yield* ServerConfig.ServerConfig;
      const written = yield* fs.readFileString(path.join(stateDir, "activity", "2026-12.ndjson"));
      assert.notInclude(written, "SECRET");
      assert.lengthOf(written.trim().split("\n"), 3);

      yield* fs.writeFileString(path.join(stateDir, "settings.json"), "{}");
      yield* fs.writeFileString(path.join(stateDir, "activity", "mine.txt"), "keep");
      yield* log.clear;
      assert.deepStrictEqual(yield* log.read(at), []);
      assert.isTrue(yield* fs.exists(path.join(stateDir, "settings.json")));
      assert.isTrue(yield* fs.exists(path.join(stateDir, "activity", "mine.txt")));
    }),
  );

  it.effect("refuses a site or command that is more than a name", () =>
    Effect.gen(function* () {
      for (const event of [
        { at, type: "site", host: "user:SECRET@example.com" },
        { at, type: "site", host: "example.com/path?token=SECRET" },
        { at, type: "command", name: "!curl SECRET" },
      ]) {
        yield* Effect.flip(decode({ op: "log", events: [event] }));
      }
    }),
  );
});
