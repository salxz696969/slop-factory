import {
  formatIdea,
  type Idea,
  IDEAS_FILE_INTRO,
  markIdea,
  parseIdeas,
  replaceIdea,
} from "@t3tools/shared/activityLog";
import { writeFileStringAtomically } from "@t3tools/shared/atomicWrite";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Context from "effect/Context";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Path from "effect/Path";
import * as Schema from "effect/Schema";
import * as Semaphore from "effect/Semaphore";

import * as ServerConfig from "../config.ts";

const localNow = DateTime.withCurrentZoneLocal(DateTime.nowInCurrentZone);

export class IdeaBoxError extends Schema.TaggedError<IdeaBoxError>()("IdeaBoxError", {
  operation: Schema.Literals(["read", "write"]),
  cause: Schema.Defect(),
}) {
  override get message(): string {
    return `Could not ${this.operation} the ideas file.`;
  }
}

/**
 * The owner's ideas for the app, in `ideas.md` beside `settings.json`. People and agents edit the
 * file too, so it is read again for every change and a file that cannot be read is never replaced.
 */
export class IdeaBox extends Context.Service<
  IdeaBox,
  {
    readonly list: Effect.Effect<ReadonlyArray<Idea>, IdeaBoxError>;
    readonly add: (input: {
      readonly text: string;
      readonly where?: string;
    }) => Effect.Effect<ReadonlyArray<Idea>, IdeaBoxError>;
    /** Does nothing when the idea changed meanwhile; the returned list shows it as it is now. */
    readonly setDone: (
      source: string,
      done: boolean,
    ) => Effect.Effect<ReadonlyArray<Idea>, IdeaBoxError>;
    readonly remove: (source: string) => Effect.Effect<ReadonlyArray<Idea>, IdeaBoxError>;
  }
>()("t3/activity/IdeaBox") {}

const make = Effect.gen(function* () {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const platform = yield* HostProcess.Platform;
  const { stateDir } = yield* ServerConfig.ServerConfig;
  const file = path.join(stateDir, "ideas.md");
  const lock = yield* Semaphore.make(1);

  const readFile = fs.readFileString(file).pipe(
    Effect.catchTags({
      PlatformError: (error) =>
        error.reason._tag === "NotFound" ? Effect.succeed(null) : Effect.fail(error),
    }),
    Effect.mapError((cause) => new IdeaBoxError({ operation: "read", cause })),
  );

  const change = Effect.fnUntraced(function* (source: string, replace: (source: string) => string) {
    const contents = (yield* readFile) ?? "";
    const next = replaceIdea(contents, source, replace);
    if (next === null || next === contents) return parseIdeas(contents);
    yield* writeFileStringAtomically({ filePath: file, contents: next }).pipe(
      Effect.provideService(FileSystem.FileSystem, fs),
      Effect.provideService(Path.Path, path),
      Effect.provideService(HostProcess.Platform, platform),
      Effect.mapError((cause) => new IdeaBoxError({ operation: "write", cause })),
    );
    return parseIdeas(next);
  }, lock.withPermit);

  const list = readFile.pipe(
    Effect.map((contents) => parseIdeas(contents ?? "")),
    Effect.withSpan("IdeaBox.list"),
  );

  const add: IdeaBox["Service"]["add"] = Effect.fn("IdeaBox.add")(function* (input) {
    const contents = yield* readFile;
    const now = DateTime.formatIsoZoned(yield* localNow);
    const idea = formatIdea({ ...input, date: now.slice(0, 16).replace("T", " ") });
    // The same words in the same minute are one press of Enter that arrived twice.
    const saved = parseIdeas(contents ?? "");
    if (saved.some(({ source }) => source === idea)) return saved;
    const before =
      contents === null || contents === ""
        ? `${IDEAS_FILE_INTRO}\n`
        : contents.endsWith("\n")
          ? ""
          : "\n";
    // Appended, so an edit made to the file at the same moment is not overwritten.
    yield* fs
      .writeFileString(file, `${before}${idea}`, { flag: "a", mode: 0o600 })
      .pipe(Effect.mapError((cause) => new IdeaBoxError({ operation: "write", cause })));
    return parseIdeas((yield* readFile) ?? "");
  }, lock.withPermit);

  const setDone: IdeaBox["Service"]["setDone"] = Effect.fn("IdeaBox.setDone")((source, done) =>
    change(source, markIdea(done)),
  );
  const remove: IdeaBox["Service"]["remove"] = Effect.fn("IdeaBox.remove")((source) =>
    change(source, () => ""),
  );

  return IdeaBox.of({ list, add, setDone, remove });
});

export const layer = Layer.effect(IdeaBox, make);
