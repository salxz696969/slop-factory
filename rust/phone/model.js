// What the server says about threads, with the rules of the window: `model.rs`, `timeline.rs`, `folds.rs`,
// `limited.rs`, `limits.rs` and `spark.rs` in `rust-ui/src`. A change there belongs here too.
export const at = (text) => (text ? Date.parse(text) || null : null);
const later = (a, b) => (a ?? -Infinity) > (b ?? -Infinity);

export const GROUPS = ["done", "input", "working", "archive"];

const tasks = (thread) => thread.pendingBackgroundTasks ?? [];

function runtime(thread) {
  const holds = (task) => task.awaited === true || ["subagent", "background_task"].includes(task.kind);
  const idle = thread.status !== "failed" && tasks(thread).some(holds);
  if (!thread.latestRunId && !idle && !thread.activityRunStatus) return undefined;
  return idle ? "idle" : (thread.activityRunStatus ?? thread.status);
}

export function isUnread(thread) {
  const quiet = thread.latestRunQuiet || ["interrupted", "cancelled"].includes(thread.status);
  const done = at(thread.latestRunCompletedAt);
  return !quiet && done !== null && later(done, at(thread.lastVisitedAt));
}

function ended(thread) {
  const ending = thread.ending?.runId === thread.latestRunId ? thread.ending : undefined;
  if (!ending) return isUnread(thread) && !thread.lineage?.sideChat ? "checking" : "ready";
  return { done: "ready", asks: "asks", unfinished: "unfinished" }[ending.kind] ?? "unchecked";
}

export function status(thread) {
  const asks = thread.pendingRuntimeRequest?.kind;
  if (asks === "user_input") return "input";
  if (asks && asks !== "auth_refresh") return "approval";
  if (tasks(thread).some((task) => task.needsUserAction === true)) return "action";
  if (thread.pendingGuestMessageCount > 0) return "request";
  const now = runtime(thread);
  if (now === "running" && thread.blockedOnThreadWait) return "waiting";
  if (now === "preparing") return "preparing";
  if (["queued", "starting", "running", "waiting"].includes(now)) return "working";
  if (now === "idle") return "waiting";
  if (thread.settledAt) return "ready";
  if (now === "failed") return thread.lastErrorClass === "usage_limit" ? "limited" : "failed";
  if (["interrupted", "cancelled", "rolled_back"].includes(now)) return "stopped";
  return now === "completed" ? ended(thread) : "ready";
}

export const isRunning = (thread) =>
  ["preparing", "queued", "starting", "running", "waiting"].includes(runtime(thread));

export const hasPlan = (thread) => thread.interactionMode === "plan" && !!thread.hasActionableProposedPlan;

function wasRead(thread) {
  const [done, seen] = [at(thread.latestRunCompletedAt), at(thread.lastVisitedAt)];
  const read = done !== null && !later(done, seen);
  const stays = !!thread.pinnedAt || later(at(thread.unsettledAt), seen);
  return read && !stays && status(thread) === "ready" && !hasPlan(thread);
}

export const isArchived = (thread) => !!thread.settledAt || wasRead(thread);

export function group(thread) {
  if (isArchived(thread)) return "archive";
  const now = status(thread);
  if (["preparing", "working", "waiting", "checking"].includes(now)) return "working";
  return now === "ready" && !hasPlan(thread) ? "done" : "input";
}

export const canBeUnread = (thread) =>
  !!thread.latestRunCompletedAt && !isRunning(thread) && !["interrupted", "cancelled"].includes(thread.status);

export const isListed = (thread) =>
  !thread.deletedAt &&
  !thread.archivedAt &&
  thread.lineage?.relationshipToParent !== "subagent" &&
  !thread.lineage?.sideChat &&
  !!thread.latestRunId;

export function activeAt(thread) {
  const run = at(thread.latestRunCompletedAt) ?? at(thread.latestRunStartedAt) ?? at(thread.latestRunRequestedAt);
  const said = at(thread.latestUserMessageAt);
  return (later(said, run) ? said : run) ?? at(thread.createdAt) ?? 0;
}

function placeOf(thread, name) {
  if (name === "done") return at(thread.latestRunCompletedAt) ?? at(thread.createdAt) ?? 0;
  if (name === "archive") return at(thread.settledAt) ?? at(thread.lastVisitedAt) ?? 0;
  return at(thread.createdAt) ?? 0;
}

/** The threads of the list and their projects. */
export class Shell {
  loaded = false;
  projects = [];
  threads = new Map();

  apply(item) {
    if (item.kind === "snapshot" && item.resolvedRepositoryIdentityRoots !== undefined) {
      for (const project of item.snapshot.projects ?? []) this.put(project);
    } else if (item.kind === "snapshot") {
      this.projects = item.snapshot.projects ?? [];
      this.threads = new Map((item.snapshot.threads ?? []).map((thread) => [thread.id, thread]));
      this.loaded = true;
    } else if (item.kind === "project.updated") this.put(item.project);
    else if (["project.removed", "project.deleted"].includes(item.kind))
      this.projects = this.projects.filter((project) => project.id !== item.projectId);
    else if (item.kind === "thread.updated") this.threads.set(item.thread.id, item.thread);
    else if (["thread.removed", "thread.deleted"].includes(item.kind)) this.threads.delete(item.threadId);
  }

  put(project) {
    const place = this.projects.findIndex((known) => known.id === project.id);
    if (place < 0) this.projects.push(project);
    else this.projects[place] = project;
  }

  project(id) {
    return this.projects.find((project) => project.id === id);
  }

  /** The threads of a group, in the order of the window. Without a project those of all. */
  inGroup(name, project) {
    const mine = [...this.threads.values()].filter(
      (thread) => (!project || thread.projectId === project) && isListed(thread) && group(thread) === name,
    );
    const order = (thread) => [thread.pinnedAt ? 0 : 1, -placeOf(thread, name)];
    return mine
      .map((thread) => [order(thread), thread])
      .sort(([a, one], [b, two]) => a[0] - b[0] || a[1] - b[1] || (one.id < two.id ? -1 : 1))
      .map(([, thread]) => thread);
  }

  /** The projects, those that were used last first. */
  recentProjects() {
    const used = new Map();
    for (const thread of this.threads.values()) {
      if (thread.deletedAt) continue;
      const time = at(thread.latestUserMessageAt) ?? at(thread.createdAt) ?? 0;
      used.set(thread.projectId, Math.max(time, used.get(thread.projectId) ?? 0));
    }
    const shown = this.projects.filter((project) => !project.archivedAt);
    return shown.sort((a, b) => (used.get(b.id) ?? 0) - (used.get(a.id) ?? 0));
  }

  /** The newest side chat of a thread. */
  sideOf(id) {
    const sides = [...this.threads.values()].filter(
      ({ lineage, deletedAt, archivedAt }) =>
        lineage?.sideChat && lineage.parentThreadId === id && !deletedAt && !archivedAt,
    );
    return sides.sort((a, b) => (at(b.createdAt) ?? 0) - (at(a.createdAt) ?? 0))[0];
  }

  /** Badge counts for the bottom group bar: Input total, Working total, Done unread only, Archive none. */
  badgeCounts(project) {
    const done = this.inGroup("done", project);
    return {
      done: done.filter((thread) => isUnread(thread)).length,
      input: this.inGroup("input", project).length,
      working: this.inGroup("working", project).length,
      archive: 0,
    };
  }

  /** Search threads across all four groups by title or project name. */
  searchThreads(query, project, nameOf) {
    const fold = (s) => String(s ?? "").normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
    const needle = fold(query).trim();
    if (!needle) return [];
    const results = [];
    for (const name of GROUPS) {
      const matches = this.inGroup(name, project).filter((thread) => {
        const title = fold(thread.title || "New thread");
        const proj = fold(nameOf ? nameOf(thread.projectId) : "");
        return title.includes(needle) || proj.includes(needle);
      });
      if (matches.length) results.push({ group: name, threads: matches });
    }
    return results;
  }
}

export const usageLevel = (pct) => (pct >= 90 ? "crit" : pct >= 70 ? "warn" : "ok");

export function deriveBtwStatus(sideThread, openConv) {
  if (openConv?.liveRun()) return "working";
  if (sideThread && isRunning(sideThread)) return "working";
  const st = sideThread ? status(sideThread) : undefined;
  if (st === "working" || st === "preparing" || st === "waiting") return "working";
  if (st === "failed" || st === "limited" || st === "stopped") return "error";
  const lastRun = openConv?.newest((r) => r.status !== "queued");
  if (lastRun && ["failed", "interrupted", "cancelled"].includes(lastRun.status)) return "error";
  if (lastAssistantText(openConv) || sideThread?.latestRunCompletedAt) return "ready";
  return "idle";
}

export function lastAssistantText(openConv) {
  if (!openConv?.items?.length) return "";
  for (let i = openConv.items.length - 1; i >= 0; i--) {
    const item = openConv.items[i];
    if (item.type === "assistant_message" && item.text?.trim()) return item.text;
  }
  return "";
}

export function messageCount(openConv) {
  if (!openConv?.items?.length) return 0;
  return openConv.items.filter(
    (item) => (item.type === "user_message" || item.type === "assistant_message") && (item.text?.trim() || item.attachments?.length),
  ).length;
}

export function runningClock(from, now) {
  const total = Math.max(0, Math.floor((now - from) / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n) => String(n).padStart(2, "0");
  return h ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

export function clockTime(value) {
  const ms = typeof value === "number" ? value : at(value);
  if (!ms) return "";
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

const isLive = (run) => ["preparing", "starting", "running", "waiting"].includes(run.status);
export const itemRuns = (item) => ["pending", "running", "waiting", "queued", "in_progress"].includes(item.status);
const failure = (item, part) => item.failure?.[part] ?? "";
const isLimit = (item) => item.type === "error" && failure(item, "class") === "usage_limit";

/** One conversation, kept up to date by its stream. */
export class Conversation {
  loaded = false;
  sequence = 0;
  thread = undefined;
  runs = new Map();
  items = [];
  requests = [];
  messages = new Map();
  history = undefined;

  /** Gives false when the stream does not fit any more, so that it must start again. */
  apply(change) {
    if (change.kind === "snapshot") {
      this.sequence = change.snapshotSequence ?? 0;
      this.history = change.hasMoreHistory ? change.historyCursor : undefined;
      this.start(change.projection);
      return true;
    }
    if (change.sequence !== undefined && change.sequence <= this.sequence) return true;
    this.sequence = change.sequence ?? this.sequence;
    if (change.kind === "event") this.event(change.event.type, change.event.payload);
    return change.kind !== "text-delta" || this.grow(change);
  }

  start(projection) {
    this.loaded = true;
    this.thread = projection.thread;
    this.runs = new Map((projection.runs ?? []).map((run) => [run.id, run]));
    this.requests = projection.runtimeRequests ?? [];
    const shown = projection.visibleTurnItems ?? [];
    this.items = shown.length ? shown.map((entry) => entry.item) : (projection.turnItems ?? []);
    this.messages = new Map();
    for (const message of projection.messages ?? []) this.hold(message);
  }

  addOlder(page) {
    this.history = page.hasMoreHistory ? page.nextCursor : undefined;
    const known = new Set(this.items.map((item) => item.id));
    const older = (page.items ?? []).map((entry) => entry.item).filter((item) => !known.has(item.id));
    this.items = [...older, ...this.items];
  }

  hold(message) {
    if (message.role === "user") this.messages.set(message.id, message.text ?? "");
  }

  event(type, payload) {
    if (type === "turn-item.updated" || type === "turn-item.created") this.put(payload);
    else if (type === "run.updated" || type === "run.created") this.runs.set(payload.id, payload);
    else if (type === "message.updated" || type === "message.created") this.hold(payload);
    else if (type.startsWith("runtime-request.")) {
      const place = this.requests.findIndex((known) => known.id === payload.id);
      if (place < 0) this.requests.push(payload);
      else this.requests[place] = payload;
    } else if (type.startsWith("thread.") && payload?.id === this.thread?.id) this.thread = payload;
  }

  put(item) {
    const place = this.items.findLastIndex((known) => known.id === item.id);
    if (place >= 0) this.items[place] = item;
    else this.items.splice(this.items.findLastIndex((known) => known.ordinal <= item.ordinal) + 1, 0, item);
  }

  /** The next piece of a reply. `offset` counts as JavaScript does. */
  grow(change) {
    const id = change.mirrorItemId ?? change.id;
    const place = this.items.findLastIndex(
      (item) => item.id === id || (change.target === "message" && item.messageId === id),
    );
    if (place < 0) return change.target !== "turn-item";
    const item = this.items[place];
    const text = item.text ?? "";
    if (change.offset > text.length) return false;
    const next = { ...item, text: text.slice(0, change.offset) + (change.chunk ?? "") };
    if (change.done) next.streaming = false;
    this.items[place] = next;
    return true;
  }

  newest(fits) {
    return [...this.runs.values()].filter(fits).reduce((a, b) => (a && a.ordinal > b.ordinal ? a : b), undefined);
  }

  liveRun() {
    return this.newest(isLive);
  }

  queued() {
    const queued = [...this.runs.values()].filter((run) => run.status === "queued");
    return queued.sort((a, b) => (a.queuePosition ?? -1) - (b.queuePosition ?? -1) || a.ordinal - b.ordinal);
  }

  request() {
    return this.requests.find((request) => request.status === "pending");
  }

  entryOf(request) {
    return this.items.findLast((item) => item.requestId === request.id);
  }

  questions(request) {
    return request.questions ?? this.entryOf(request)?.questions ?? [];
  }

  canDismiss(request) {
    return request.responseCapability?.type === "message" || this.entryOf(request)?.responseMode === "message";
  }

  /** The entry that says that the last reply ended at a limit. */
  limit() {
    const run = this.newest((one) => one.status !== "queued");
    if (run?.status !== "failed") return undefined;
    return this.items.findLast((item) => item.runId === run.id && isLimit(item));
  }

  /** The reply that can go on where it ended. */
  unfinished() {
    const last = this.newest((run) => run.status !== "queued" && !(run.status === "cancelled" && !run.startedAt));
    return last && (last.status === "interrupted" || this.limit()) ? last.id : undefined;
  }

  holdsQueue() {
    return this.queued().some((run) => run.queueHeld);
  }

  canGoOn() {
    return this.unfinished() ? !this.request() : this.holdsQueue();
  }
}

const TOOLS = ["command_execution", "file_change", "file_search", "web_search", "dynamic_tool", "approval_request"];
export const isTool = (item) => TOOLS.includes(item.type) || (item.type === "user_input_request" && itemRuns(item));
const isAnswered = (item) => !!item.questionAnswer;
const isAsync = (item) => item.type === "assistant_message" && item.delivery === "async";

function isShown(item) {
  if (["checkpoint", "run_interrupt_request", "handoff"].includes(item.type)) return false;
  if (item.type === "approval_request") return !itemRuns(item);
  if (item.type === "assistant_message" || item.type === "reasoning") return !!item.text?.trim();
  return !(item.type === "command_execution" && item.input === "Preparing workspace" && item.status === "completed");
}

const joins = (item) =>
  item.type === "user_message" && ["steer", "promoted_queued_to_steer"].includes(item.inputIntent);
const notRead = (item) => joins(item) && item.status === "pending";

/** The label above a message that joined a running reply. */
export function delivery(items, place) {
  const item = items[place];
  if (item.type !== "user_message") return "";
  if (item.status === "failed") return "Not sent";
  if (!joins(item)) return "";
  if (item.status === "cancelled") return "Cancelled";
  const before = items[place - 1];
  if (before && joins(before) && notRead(before) === notRead(item)) return "";
  return notRead(item) ? "Read at the next step" : "Steer";
}

const RICH = /(?:^#{1,6}\s+\S|^```|^\|.+\|\s*$)/m;
const LIST = /^\s*(?:[-*+]|\d+\.)\s+\S/gm;
const PAUSE = /(?:^|[\s._:/-])(?:askuserquestion|ask_question|request_secret)$/i;
const PAUSES = [
  "user_input_request",
  "approval_request",
  "secret_request",
  "link_request",
  "feedback_request",
  "handoff_request",
];
const HOUSEKEEPING =
  /(?:^|[._:/-])(?:watch_pull_request|unwatch_pull_request|link_pull_requests?|link_issue|t3_background_wait|taskstop|manage_task|t3_preview_close|preview_close|device_close|t3_thread_organize)$/i;
const NOTE =
  /^(?:now )?(?:let me|i(?:['’]ll| will| am|['’]m) (?:now |going to )?(?:check|read|look|inspect|run|search|edit|update|fix|test|verify|start|open|create|write|build|investigate|fetch|pull|push|commit|wait|watch|review|compare|trace|find|grep|scan|query|continue|proceed|try|clean|kill|stop)|i(?:['’]m| am) (?:now |still |currently )?(?:check|read|look|inspect|runn|search|edit|updat|fix|test|verify|start|open|creat|writ|build|investigat|fetch|pull|push|committ|wait|watch|review|compar|trac|find|grepp|scann|query|continu|proceed|try|clean|kill|stopp)ing)\b/i;
const OPENER =
  /^(?:now )?let me\s+(?:just |briefly )?(?:take a (?:moment|second) to )?(?:know|be (?:clear|honest|direct|upfront|explicit)|summari[sz]e|explain|clarify|recap|answer|restate|reiterate)\b/i;

const lists = (text) => text.match(LIST)?.length ?? 0;
const isNote = (text) =>
  text.length < 320 && !text.includes("\n\n") && !RICH.test(text) && !lists(text) && NOTE.test(text) && !OPENER.test(text);
const isPause = (item) => PAUSES.includes(item.type) || PAUSE.test(item.toolName ?? "");

/** The answer just before this place, going back over thoughts and what `skips` accepts. */
function before(items, place, skips) {
  const item = items.slice(0, place).findLast((one) => one.type !== "reasoning" && !skips(one));
  return item?.type === "assistant_message" ? item : undefined;
}

/** The answers of a finished turn that stay besides its last one. */
export function kept(items) {
  const found = new Set();
  const add = (item) => item && item.phase !== "commentary" && found.add(item.id);
  items.forEach((item, place) => {
    if (isAsync(item)) found.add(item.id);
    else if (isAnswered(item)) add(before(items, place, (one) => isAsync(one) || PAUSE.test(one.toolName ?? "")));
    else if (item.type === "user_message") {
      let paused = false;
      const answer = before(items, place, (one) => {
        paused ||= isPause(one);
        return isAsync(one) || isPause(one);
      });
      const text = answer?.text.trim() ?? "";
      if (paused || (text.length >= 120 && !isNote(text))) add(answer);
    }
  });
  const last = items.findLastIndex((item) => item.type === "assistant_message" && !isAsync(item));
  if (last >= 0) {
    const real = beforeSignOff(items, last);
    if (real) found.add(real);
  }
  return found;
}

/** The real answer, when the last one is only a short word after it. */
function beforeSignOff(items, last) {
  const end = items[last].text.trim();
  if (end.length > 260 || RICH.test(end) || lists(end) >= 2) return undefined;
  let [tidying, work] = [0, 0];
  const answer = before(items, last, (item) => {
    if (item.type === "assistant_message") return isAsync(item) || item.text.trim().length < 180;
    if (HOUSEKEEPING.test(item.toolName ?? "")) return ++tidying <= 4;
    if (isPause(item) || item.type === "user_message") return false;
    return ++work <= 1;
  });
  if (!answer) return undefined;
  const text = answer.text.trim();
  const stays = !answer.phase && (work === 0 || text.length >= 400) && text.length * 2 >= end.length * 3 && !isNote(text);
  return stays ? answer.id : undefined;
}

/** How long a turn took, as in `Worked for 1.5s`. */
export function took(ms) {
  if (ms < 1000) return `${Math.max(1, ms)}ms`;
  if (ms < 10_000) return `${Math.round(ms / 100) / 10}s`;
  const total = Math.round(ms / 1000);
  const [hours, minutes, seconds] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  if (!hours) return minutes ? `${minutes}m ${seconds}s` : `${seconds}s`;
  return `${hours}h${minutes ? ` ${minutes}m` : ""}${seconds || minutes ? ` ${seconds}s` : ""}`;
}

export function ago(time, now) {
  const minutes = Math.floor(Math.max(0, now - time) / 60_000);
  if (!minutes) return "now";
  if (minutes < 60) return `${minutes}m`;
  return minutes < 1440 ? `${Math.floor(minutes / 60)}h` : `${Math.floor(minutes / 1440)}d`;
}

export function running(from, now) {
  const seconds = Math.floor(Math.max(0, now - from) / 1000);
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  return `${Math.floor(seconds / 3600)}h ${Math.floor(seconds / 60) % 60}m`;
}

/**
 * The rows of a conversation: `{ kind, key, ... }` with the kinds person, text, failure, fold, group, entry and live.
 * `opened` holds the keys of the folds and groups that are open.
 */
export function rows(open, opened) {
  const made = [];
  const answered = new Set(open.items.filter(isAnswered).map((item) => item.requestId));
  const repeats = (item) => {
    const id = item.messageId ?? "";
    return id.startsWith("async-answer:") && answered.has(id.slice("async-answer:".length));
  };
  const limit = open.limit();
  const shown = [];
  open.items.forEach((item, place) => {
    const back = open.runs.get(item.runId)?.status === "rolled_back";
    if (isShown(item) && !back && !repeats(item) && !(limit && item.runId === limit.runId && isLimit(item)))
      shown.push(place);
  });
  const newest = open.newest((run) => run.status !== "queued");
  for (let from = 0; from < shown.length; ) {
    const id = open.items[shown[from]].runId;
    let to = from + 1;
    while (to < shown.length && open.items[shown[to]].runId === id) to++;
    const entries = shown.slice(from, to);
    turn(open, open.runs.get(id) ?? oldRun(open, id, entries), newest, entries, opened, made);
    from = to;
  }
  // A reply that has no entry yet works too.
  const live = open.liveRun();
  if (live && !made.some((row) => row.kind === "live"))
    made.push({ kind: "live", key: "live", run: live.id, since: at(live.startedAt) ?? at(live.requestedAt) });
  return made;
}

/** Older pages come without their runs, so what is known of one is in its entries. */
function oldRun(open, id, entries) {
  const items = entries.map((place) => open.items[place]);
  if (!id || items.some((item) => itemRuns(item) || item.streaming)) return undefined;
  const times = (part) => items.map((item) => item[part]).filter(Boolean).sort();
  return { id, status: "completed", startedAt: times("startedAt")[0], completedAt: times("completedAt").at(-1) };
}

function turn(open, run, newest, entries, opened, made) {
  const item = (place) => open.items[place];
  const person = (place) => made.push({ kind: "person", key: item(place).id, place });
  if (run?.status === "queued") return;
  const live = !!run && isLive(run);
  const waits = (place) => live && notRead(item(place));
  let start = entries.findIndex((place) => item(place).type !== "user_message" || waits(place));
  if (start < 0) start = entries.length;
  entries.slice(0, start).forEach(person);
  const rest = entries.slice(start);
  if (!run) return work(open, rest, opened, made);
  if (live) {
    work(open, rest.filter((place) => !waits(place)), opened, made);
    // Nothing else on the screen shows what the agent does (Row::Live in rust-ui/src/timeline.rs).
    const busy = (place) => item(place).streaming || (itemRuns(item(place)) && item(place).type !== "user_message");
    const thinks = !rest.some(busy);
    made.push({ kind: "live", key: "live", run: run.id, since: at(run.startedAt) ?? at(run.requestedAt), thinks });
    rest.filter(waits).forEach(person);
    return;
  }
  const last = rest.findLastIndex((place) => item(place).type === "assistant_message");
  const stopped = rest.some((place) => item(place).type === "run_interrupt_result");
  const split = last < 0 ? rest.length : last;
  const marks = (place) =>
    ["error", "system_notice", "run_interrupt_result", "notification"].includes(item(place).type) ||
    isAnswered(item(place));
  const answers = kept(rest.map(item));
  const stays = (place) => marks(place) || item(place).type === "user_message" || answers.has(item(place).id);
  if ((stopped && newest?.id === run.id) || rest.slice(0, split).every(stays)) return work(open, rest, opened, made);
  const from = at(run.startedAt) ?? at(run.requestedAt);
  const time = from && run.completedAt ? took(at(run.completedAt) - from) : "";
  const cutOff = rest.slice(0, split).some(marks) && !stopped && run.status === "cancelled";
  const byPerson = stopped || (["interrupted", "cancelled"].includes(run.status) && !cutOff);
  let label = byPerson
    ? time ? `You stopped after ${time}` : "You stopped this response"
    : time ? `Worked for ${time}` : "Worked";
  let key = run.id;
  for (let begin = 0; ; ) {
    const next = rest.slice(begin, split).findIndex((place) => item(place).type === "user_message");
    const end = next < 0 ? split : begin + next;
    const part = rest.slice(begin, end);
    if (!part.every(stays) || begin === 0) made.push({ kind: "fold", key: `fold:${key}`, label, open: opened.has(`fold:${key}`) });
    work(open, opened.has(`fold:${key}`) ? part : part.filter(stays), opened, made);
    if (end === split) break;
    begin = end;
    while (begin < rest.length && item(rest[begin]).type === "user_message") person(rest[begin++]);
    const said = item(rest[begin - 1]);
    let done;
    for (const place of rest.slice(begin)) {
      if (item(place).type === "user_message") break;
      const time = at(item(place).completedAt);
      if (later(time, done)) done = time;
    }
    label = said.startedAt && done ? `Continued for ${took(done - at(said.startedAt))}` : "Continued";
    key = `${run.id}:steer:${said.id}`;
    if (begin >= split) break;
  }
  work(open, rest.slice(split), opened, made);
}

function work(open, entries, opened, made) {
  const item = (place) => open.items[place];
  const entry = (place, inset) => {
    const id = item(place).id;
    made.push({ kind: "entry", key: id, place, inset });
    if (opened.has(id)) made.push({ kind: "detail", key: `detail:${id}`, place, inset });
  };
  for (let from = 0; from < entries.length; ) {
    let to = from;
    while (to < entries.length && (isTool(item(entries[to])) || item(entries[to]).type === "reasoning")) to++;
    const calls = entries.slice(from, to);
    if (calls.some((place) => isTool(item(place)))) {
      const live = calls.findLast((place) => itemRuns(item(place)));
      if (calls.length > 1 && live === undefined) {
        const key = `group:${item(calls[0]).id}`;
        made.push({ kind: "group", key, places: calls, open: opened.has(key) });
        if (opened.has(key)) calls.forEach((place) => entry(place, true));
      } else entry(live ?? calls[0], false);
      from = to;
      continue;
    }
    const place = entries[from++];
    const kind = { assistant_message: "text", user_message: "person", error: "failure" }[item(place).type];
    if (kind) made.push({ kind, key: item(place).id, place });
    else entry(place, false);
  }
}

const firstLine = (text) =>
  ((text ?? "").split("\n").map((line) => line.trim()).find(Boolean) ?? "").replaceAll("**", "").replace(/^[# ]+/, "");

/** The path from the folder of the project on. */
export function shortPath(path, root) {
  const [whole, folder] = [path ?? "", root ?? ""].map((text) => text.replaceAll("\\", "/"));
  const base = folder.replace(/\/+$/, "");
  if (!base || !whole.startsWith(`${base}/`)) return whole;
  return base.split("/").at(-1) + whole.slice(base.length);
}

/** The picture and the words of one entry. */
export function describe(item, root) {
  const state = (done) => {
    if (item.status === "failed") return `Failed · ${done}`;
    if (item.status === "declined") return `Declined · ${done}`;
    if (["interrupted", "cancelled", "stopped"].includes(item.status)) return `Stopped · ${done}`;
    return itemRuns(item) ? `Running · ${done}` : done;
  };
  const title = item.title ?? "";
  switch (item.type) {
    case "command_execution":
      return ["terminal", state(item.description || firstLine(item.input) || "Command")];
    case "file_change": {
      const create = item.operation === "create";
      let words = create ? "Created" : "Edited";
      if (item.status === "failed") words = create ? "Failed to create" : "Failed to edit";
      else if (item.status === "declined") words = "Declined ·";
      else if (itemRuns(item)) words = create ? "Creating" : "Editing";
      return ["square-pen", `${words} ${shortPath(item.fileName, root)}`];
    }
    case "file_search":
      return ["search", title || "Searched files"];
    case "web_search":
      return ["globe", title || "Searched the web"];
    case "dynamic_tool": {
      const icon = { Read: "eye", Grep: "search", Glob: "search" }[item.toolName] ?? "wrench";
      return [icon, state(title || item.toolName || "Tool call")];
    }
    case "subagent":
      return ["bot", title || "Subagent"];
    case "reasoning":
      return ["clock", item.text.replaceAll("**", "").split(/\s+/).join(" ").trim()];
    case "todo_list": {
      const steps = item.steps ?? [];
      const done = steps.filter((step) => step.status === "completed").length;
      const current = steps.find((step) => step.status !== "completed");
      const text = current?.text ?? current?.step;
      return ["list-todo", `Tasks ${done}/${steps.length}${text ? ` · ${text}` : ""}`];
    }
    case "approval_request":
      return ["message-circle", "Approval requested"];
    case "user_input_request":
      return ["message-circle", (!itemRuns(item) && item.questions?.[0]?.question) || "Input requested"];
    case "run_interrupt_result":
      return ["circle-stop", "Run interrupted"];
    case "compaction":
      return ["zap", itemRuns(item) ? "Compacting context" : "Context compacted"];
    case "system_notice":
      return ["circle-alert", firstLine(item.message)];
    case "notification":
      return ["factory", item.summary ?? ""];
    case "proposed_plan":
      return ["check", "Proposed plan"];
    case "fork":
      return ["git-fork", "Forked from conversation"];
    case "thread_created":
      return ["zap", "Thread created"];
    default:
      return ["zap", title || item.type.replaceAll("_", " ")];
  }
}

/** What the person answered, shown behind the question. */
export function answerOf(item) {
  const answers = item.questionAnswer?.answers;
  if (!answers) return "";
  return Object.values(answers).map((one) => (Array.isArray(one) ? one.join(", ") : one)).join(" · ");
}

const RANKS = ["edit", "command", "web", "search", "read", "tool"];

/** Several tool calls in words, such as `Ran 2 commands and changed 1 file`. */
export function summary(items) {
  const counts = new Map();
  for (const item of items) {
    if (["approval_request", "reasoning"].includes(item.type)) continue;
    const ofTool = { Read: "read", Grep: "search", Glob: "search" }[item.toolName] ?? "tool";
    const ofType = { command_execution: "command", file_change: "edit", file_search: "search", web_search: "web" };
    const action = ofType[item.type] ?? ofTool;
    if (!counts.has(action)) counts.set(action, new Set());
    counts.get(action).add(action === "edit" ? item.fileName : item.id);
  }
  const only = counts.size === 1 ? [...counts.keys()][0] : "";
  const icons = { command: "terminal", edit: "square-pen", search: "search", web: "globe", read: "eye" };
  const limit = [...counts.keys()].map((action) => RANKS.indexOf(action)).sort((a, b) => a - b)[1] ?? 9;
  const parts = [];
  let rest = 0;
  for (const [action, { size }] of counts) {
    const s = size === 1 ? "" : "s";
    if (RANKS.indexOf(action) > limit) rest += size;
    else
      parts.push(
        {
          command: `Ran ${size} command${s}`,
          edit: `Changed ${size} file${s}`,
          read: `Read ${size} file${s}`,
          search: `Searched code ${size} time${s}`,
          web: `Searched the web ${size} time${s}`,
          tool: `Used ${size} tool${s}`,
        }[action],
      );
  }
  if (rest) parts.push(`Performed ${rest} other action${rest === 1 ? "" : "s"}`);
  const words = parts.map((part, place) => (place ? part[0].toLowerCase() + part.slice(1) : part));
  const text =
    words.length > 2 ? `${words.slice(0, -1).join(", ")}, and ${words.at(-1)}` : words.join(" and ") || "Used tools";
  return [icons[only] ?? "hammer", text];
}

/** `6d`, `4h30m` or `12m`. */
export function timeLeft(ms) {
  const minutes = Math.floor((Math.max(0, ms) + 59_999) / 60_000);
  if (minutes < 60) return `${minutes}m`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)}h${String(minutes % 60).padStart(2, "0")}m`;
  return `${Math.floor(minutes / 1440)}d`;
}

function pickReadings(windows, now) {
  const kind = (name) => windows.find((one) => one.kind === name);
  const weekly = windows.find((one) => one.id === "seven_day") ?? kind("weekly");
  let shown = [kind("session"), weekly].filter(Boolean);
  if (!shown.length) shown = windows.slice(0, 2);
  return shown.map((one) => {
    const resets = at(one.resetsAt);
    return {
      name: { session: "5-hour", weekly: "Weekly", monthly: "Monthly" }[one.kind] ?? one.label,
      used: 100 - Math.round(100 - Math.min(100, Math.max(0, one.usedPercent ?? 0))),
      left: resets && resets > now ? timeLeft(resets - now) : undefined,
      resets,
    };
  });
}

/** The session limit, then the weekly one; the first two for agents that have neither. */
export function readings(limits, now) {
  return pickReadings(limits?.windows ?? [], now);
}

/** Limits grouped by model pool when an account reports more than one. */
export function readingGroups(limits, now) {
  const windows = limits?.windows ?? [];
  const names = [];
  for (const one of windows) {
    const name = typeof one.group === "string" ? one.group.trim() : "";
    if (name && !names.includes(name)) names.push(name);
  }
  if (names.length > 1) {
    return names
      .map((name) => ({
        name,
        readings: pickReadings(
          windows.filter((one) => (typeof one.group === "string" ? one.group.trim() : "") === name),
          now,
        ),
      }))
      .filter((group) => group.readings.length);
  }
  const list = pickReadings(windows, now);
  return list.length ? [{ name: "", readings: list }] : [];
}

/** Why an account shows no limits. */
export function noLimits(limits) {
  const { reason, message } = limits?.unavailable ?? {};
  if (reason === "unsupported") return message ?? "This account has no subscription limits.";
  return reason === "probeFailed" ? (message ?? "Could not read limits.") : "No limits reported.";
}

/** Whether an account has used so much of what counts for a model. The rule of `is_used` in `core/limited.rs`. */
export function isUsed(provider, model, most, now) {
  const windows = provider?.usageLimits?.windows ?? [];
  const has = (...ids) => windows.some((one) => ids.includes(one.id));
  const claude = provider?.driver === "claudeAgent";
  const google = provider?.driver === "antigravity";
  const plan = claude ? has("five_hour", "seven_day") : provider?.driver === "codex" && has("primary", "secondary");
  const token = model.toLowerCase().replace(/[^a-z0-9]+/g, "_");
  const googleGemini = model.toLowerCase().startsWith("gemini");
  return windows.some((one) => {
    const id = one.id ?? "";
    const ofModel = claude && id.startsWith("seven_day_") ? id.slice("seven_day_".length) : "";
    const over = at(one.resetsAt);
    let googleMatch = true;
    if (google && model) {
      const group = (one.group ?? "").toLowerCase();
      const idLower = id.toLowerCase();
      const isGeminiWindow = group.includes("gemini") || idLower.startsWith("gemini");
      const isOtherWindow = (group && !group.includes("gemini")) || idLower.startsWith("3p");
      googleMatch = googleGemini ? !isOtherWindow : !isGeminiWindow;
    }
    return (
      (one.usedPercent ?? 0) >= most &&
      !(plan && id === (claude ? "monthly_spend" : "individual")) &&
      token.includes(ofModel) &&
      googleMatch &&
      (over === null || over > now)
    );
  });
}

const WORDS =
  "Assembling Baking Bolting Brewing Buffing Cogitating Concocting Conjuring Cooking Crafting Cranking Crunching Doodling Fermenting Fiddling Finagling Forging Greasing Hammering Hatching Juggling Kneading Marinating Moseying Mulling Noodling Percolating Pondering Puzzling Riveting Ruminating Scheming Shucking Simmering Smelting Stewing Tinkering Welding Whirring Wrangling".split(
    " ",
  );

/** The word of a run after so many seconds, for what the agent does. */
export function word(run, seconds) {
  let first = 0n;
  for (const byte of new TextEncoder().encode(run)) first = BigInt.asUintN(64, first * 31n + BigInt(byte));
  return WORDS[(Number(first % 40n) + Math.floor(Math.max(0, seconds) / 24) * 7) % 40];
}

const COLORS = {
  gray: "#99a1af",
  red: "#ff6467",
  orange: "#ff8904",
  amber: "#ffb900",
  yellow: "#fdc700",
  lime: "#9ae600",
  green: "#05df72",
  emerald: "#00d492",
  teal: "#00d5be",
  cyan: "#00d3f2",
  sky: "#00bcff",
  blue: "#51a2ff",
  indigo: "#7c86ff",
  violet: "#a684ff",
  purple: "#c27aff",
  fuchsia: "#ed6aff",
  pink: "#fb64b6",
  rose: "#ff637e",
};

/** The color of a project: the chosen one, or one made from its name. */
export function colorOf(project, barColors = {}) {
  const icon = project.projectIcon;
  const saved = icon?.kind === "monogram" || icon?.kind === "lucide" ? undefined : barColors[project.id];
  const chosen = COLORS[saved ?? icon?.color];
  if (chosen) return chosen;
  const colors = Object.values(COLORS);
  let place = 0;
  for (const letter of (project.title ?? "").trim().toLowerCase() || "project")
    place = (place * 31 + letter.codePointAt(0)) % colors.length;
  return colors[place];
}

/** The letters of a project without an icon. */
export function monogram(name) {
  const words = (name ?? "").match(/[\p{L}\p{N}]+/gu)?.map((word) => [...word]);
  if (!words) return "PR";
  const first = words[0];
  const digit = first.slice(1).find((letter) => /\p{N}/u.test(letter));
  return (first[0] + (digit ?? (words.length > 1 ? words.at(-1)[0] : first.at(-1)))).toUpperCase();
}

/** The first words of a message, until the thread gets a better title. */
export const titleFrom = (text) => [...text.split(/\s+/).filter(Boolean).join(" ")].slice(0, 80).join("").trimEnd();
