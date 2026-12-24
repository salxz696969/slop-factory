import { ActivityEvent } from "@t3tools/shared/activityLog";
import * as Arr from "effect/Array";
import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";

import * as ServerConfig from "../config.ts";

const MONTH_FILE = /^\d{4}-\d\d\.ndjson$/;
// More than a week of heavy use, and little enough to send to the page in one answer.
const MAX_READ_EVENTS = 50_000;

const encodeEvent = Schema.encodeEffect(Schema.fromJsonString(ActivityEvent));
const decodeLine = Schema.decodeUnknownOption(Schema.fromJsonString(ActivityEvent));

export class ActivityLogError extends Schema.TaggedError<ActivityLogError>()("ActivityLogError", {
  operation: Schema.Literals(["append", "read", "clear"]),
  cause: Schema.Defect(),
}) {
  override get message(): string {
    return `Could not ${this.operation} the activity log.`;
  }
}

/**
 * The owner's own record of what they do in the app: plain NDJSON, one file per month, beside
 * `settings.json`. It stays on this machine. Telemetry, feedback and diagnostics must not read it.
 */
export class ActivityLog extends Context.Service<
  ActivityLog,
  {
    readonly append: (
      events: ReadonlyArray<ActivityEvent>,
    ) => Effect.Effect<void, ActivityLogError>;
    readonly read: (since: string) => Effect.Effect<ReadonlyArray<ActivityEvent>, ActivityLogError>;
    readonly clear: Effect.Effect<void, ActivityLogError>;
  }
>()("t3/activity/ActivityLog") {}

const make = Effect.gen(function* () {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const { stateDir } = yield* ServerConfig.ServerConfig;
  const directory = path.join(stateDir, "activity");
  // Appends from two windows must not mix their lines, and a clear must not race an append.
  const lock = yield* Semaphore.make(1);

  const monthFiles = fs.readDirectory(directory).pipe(
    Effect.catchTags({
      PlatformError: (error) =>
        error.reason._tag === "NotFound" ? Effect.succeed([]) : Effect.fail(error),
    }),
    Effect.map((names) => names.filter((name) => MONTH_FILE.test(name)).toSorted()),
  );

  const append: ActivityLog["Service"]["append"] = Effect.fn("ActivityLog.append")(
    function* (events) {
      if (events.length === 0) return;
      yield* fs.makeDirectory(directory, { recursive: true, mode: 0o700 });
      const months = Arr.groupBy(events, (event) => event.at.slice(0, 7));
      for (const [month, monthEvents] of Object.entries(months)) {
        const lines = yield* Effect.forEach(monthEvents, (event) => encodeEvent(event));
        yield* fs.writeFileString(
          path.join(directory, `${month}.ndjson`),
          lines.map((line) => `${line}\n`).join(""),
          { flag: "a", mode: 0o600 },
        );
      }
    },
    lock.withPermit,
    Effect.mapError((cause) => new ActivityLogError({ operation: "append", cause })),
  );

  const read: ActivityLog["Service"]["read"] = Effect.fn("ActivityLog.read")(
    function* (since) {
      const files = (yield* monthFiles).filter((name) => name.slice(0, 7) >= since.slice(0, 7));
      const events: Array<ActivityEvent> = [];
      for (const name of files) {
        const contents = yield* fs.readFileString(path.join(directory, name));
        for (const line of contents.split("\n")) {
          // A line cut short by a crash, or one a person changed, must not hide the others.
          const event = line === "" ? Option.none() : decodeLine(line);
          if (Option.isSome(event) && event.value.at >= since) events.push(event.value);
        }
      }
      return events.slice(-MAX_READ_EVENTS);
    },
    Effect.mapError((cause) => new ActivityLogError({ operation: "read", cause })),
  );

  const clear: ActivityLog["Service"]["clear"] = Effect.gen(function* () {
    for (const name of yield* monthFiles) yield* fs.remove(path.join(directory, name));
  }).pipe(
    lock.withPermit,
    Effect.mapError((cause) => new ActivityLogError({ operation: "clear", cause })),
    Effect.withSpan("ActivityLog.clear"),
  );

  return ActivityLog.of({ append, read, clear });
});

export const layer = Layer.effect(ActivityLog, make);
