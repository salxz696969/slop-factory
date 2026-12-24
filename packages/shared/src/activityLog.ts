import * as Schema from "effect/Schema";

/** One address for the activity log and the idea box. Every request is a POST that names an `op`. */
export const ACTIVITY_PATH = "/api/activity";
export const ACTIVITY_BATCH_MAX = 200;
export const IDEA_MAX_CHARS = 10_000;

// Names and ids only: every field is short, and free text has no field to go in.
const Name = Schema.String.check(Schema.isMaxLength(200));
const Word = Schema.String.check(Schema.isPattern(/^[\w.:+-]{1,80}$/));
const Seconds = Schema.Int.check(Schema.isBetween({ minimum: 0, maximum: 7 * 86_400 }));

const at = Schema.String.check(Schema.isPattern(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d{1,3})?Z$/));
const place = {
  project: Schema.optionalKey(Name),
  threadId: Schema.optionalKey(Name),
};

export const ActivityEvent = Schema.Union([
  Schema.Struct({ at, type: Schema.Literal("app"), state: Schema.Literals(["opened", "closed"]) }),
  /** Time without any input. `at` is when the owner came back. */
  Schema.Struct({ at, type: Schema.Literal("idle"), seconds: Seconds }),
  /** A stretch of time in one place. `at` is its end. */
  Schema.Struct({
    at,
    type: Schema.Literal("time"),
    ...place,
    /** Settings, Usage and Activity, which belong to no thread. */
    page: Schema.optionalKey(Word),
    panel: Schema.optionalKey(Word),
    seconds: Seconds,
  }),
  Schema.Struct({
    at,
    type: Schema.Literal("message"),
    ...place,
    model: Name,
    account: Name,
  }),
  Schema.Struct({
    at,
    type: Schema.Literal("thread"),
    ...place,
    action: Schema.Literals(["created", "finished", "failed", "stopped", "archived"]),
  }),
  Schema.Struct({
    at,
    type: Schema.Literal("command"),
    name: Word,
    /** The keys pressed, or absent when it was picked from the command list. */
    keys: Schema.optionalKey(Schema.String.check(Schema.isMaxLength(40))),
  }),
  Schema.Struct({
    at,
    type: Schema.Literal("file"),
    ...place,
    path: Schema.String.check(Schema.isMaxLength(400)),
  }),
  /** `host` cannot hold a path, a query or a password. */
  Schema.Struct({
    at,
    type: Schema.Literal("site"),
    ...place,
    host: Schema.String.check(
      Schema.isMaxLength(253),
      Schema.isPattern(/^(\[[\da-f:.]+\]|[\p{L}\p{N}._-]+)$/iu),
    ),
  }),
]);
export type ActivityEvent = typeof ActivityEvent.Type;

export const Idea = Schema.Struct({
  /** The idea's exact lines in `ideas.md`, which name it: the file has no ids. */
  source: Schema.String,
  text: Schema.String,
  done: Schema.Boolean,
  /** When and where it was written, as the file says it. Absent for one an agent added by hand. */
  written: Schema.NullOr(Schema.String),
});
export type Idea = typeof Idea.Type;

const IdeaSource = Schema.String.check(Schema.isMaxLength(IDEA_MAX_CHARS * 4));

export const ActivityRequest = Schema.Union([
  Schema.Struct({
    op: Schema.Literal("log"),
    events: Schema.Array(ActivityEvent).check(Schema.isMaxLength(ACTIVITY_BATCH_MAX)),
  }),
  Schema.Struct({ op: Schema.Literal("read"), since: at }),
  Schema.Struct({ op: Schema.Literal("clear") }),
  Schema.Struct({ op: Schema.Literal("ideas") }),
  Schema.Struct({
    op: Schema.Literal("idea.add"),
    text: Schema.String.check(Schema.isMaxLength(IDEA_MAX_CHARS), Schema.isPattern(/\S/)),
    where: Schema.optionalKey(Name),
  }),
  Schema.Struct({ op: Schema.Literal("idea.done"), source: IdeaSource, done: Schema.Boolean }),
  Schema.Struct({ op: Schema.Literal("idea.delete"), source: IdeaSource }),
]);
export type ActivityRequest = typeof ActivityRequest.Type;

export const ActivityEvents = Schema.Struct({ events: Schema.Array(ActivityEvent) });
export const Ideas = Schema.Struct({ ideas: Schema.Array(Idea) });

const ITEM_START = /^- \[([ xX])\] ?(.*)$/;
const WRITTEN_LINE = /^_(\d{4}-\d\d-\d\d.*)_$/;

export const IDEAS_FILE_INTRO = `# Ideas

Ideas for Slop Factory, written in the app with Alt+N. A tick means it is done.
`;

/**
 * Splits `ideas.md` into its ideas and everything else, so that a change to one idea keeps every
 * other line as it was, whoever wrote it. Joining the parts' sources gives the file back.
 */
function splitIdeas(file: string): ReadonlyArray<{ source: string; idea: Idea | null }> {
  const parts: Array<{ source: string; idea: Idea | null }> = [];
  const lines = file.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  const bare = (line: string) => line.replace(/\r?\n$/, "");
  for (let index = 0; index < lines.length;) {
    const start = ITEM_START.exec(bare(lines[index]!));
    let end = index + 1;
    if (start) {
      // Indented lines continue the idea; blank ones do too when an indented line follows.
      for (let next = end; next < lines.length; next += 1) {
        const line = bare(lines[next]!);
        if (/^\s+\S/.test(line)) end = next + 1;
        else if (line.trim() !== "") break;
      }
    }
    const source = lines.slice(index, end).join("");
    index = end;
    if (!start) {
      parts.push({ source, idea: null });
      continue;
    }
    const [first = "", ...rest] = source.split("\n").map((line) => line.replace(/\r$/, ""));
    const text = [ITEM_START.exec(first)?.[2] ?? "", ...rest.map((line) => line.slice(2))];
    while (text.length > 1 && text.at(-1) === "") text.pop();
    const written = text.length > 1 ? WRITTEN_LINE.exec(text.at(-1)!) : null;
    if (written) text.pop();
    parts.push({
      source,
      idea: {
        source,
        text: text.join("\n"),
        done: start[1] !== " ",
        written: written?.[1] ?? null,
      },
    });
  }
  return parts;
}

export function parseIdeas(file: string): ReadonlyArray<Idea> {
  return splitIdeas(file).flatMap(({ idea }) => (idea ? [idea] : []));
}

export function formatIdea(input: { text: string; date: string; where?: string }): string {
  const [first = "", ...rest] = input.text.replaceAll("\r\n", "\n").trim().split("\n");
  const where = input.where?.replace(/\s+/g, " ").trim();
  const lines = [...rest, `_${input.date}${where ? `, in ${where}` : ""}_`];
  return `- [ ] ${first}\n${lines.map((line) => (line === "" ? "\n" : `  ${line}\n`)).join("")}`;
}

/** The file with one idea replaced, or null when it is not there any more. */
export function replaceIdea(
  file: string,
  source: string,
  replace: (source: string) => string,
): string | null {
  const parts = splitIdeas(file);
  const index = parts.findIndex((part) => part.idea?.source === source);
  if (index === -1) return null;
  return parts.map((part, at) => (at === index ? replace(part.source) : part.source)).join("");
}

export const markIdea = (done: boolean) => (source: string) =>
  source.replace(/^- \[[ xX]\]/, done ? "- [x]" : "- [ ]");
