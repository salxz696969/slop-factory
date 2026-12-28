// The page for the phone: the threads in their four groups, one thread, its btw chat, and the sheets.
import { ICONS } from "./icons.js";
import { LOST, Net } from "./net.js";
import { esc, markdown, plain } from "./words.js";
import * as model from "./model.js";
import { ReplyReveal } from "./writing.js";

const $ = (id) => document.getElementById(id);
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const colors = { duration: 150, easing: "cubic-bezier(0.4, 0, 0.2, 1)" };
const fold = { duration: 150, easing: "ease-out" };
const popup = "cubic-bezier(0.22, 1, 0.36, 1)";

function appear(element) {
  if (!reducedMotion.matches)
    element.animate({ opacity: [0.55, 1], translate: ["0 4px", "0 0"] }, fold);
}

function highlight(element) {
  if (reducedMotion.matches || !element) return;
  element.animate([{ backgroundColor: "transparent" }, {}], colors);
  element.querySelector(".tick")?.animate({ opacity: [0, 1], scale: [0.6, 1] }, {
    duration: 200, easing: "cubic-bezier(0, 0, 0.2, 1)",
  });
}

const { at } = model;
const uuid = () =>
  crypto.randomUUID?.() ??
  "10000000-1000-4000-8000-100000000000".replace(/[018]/g, (digit) =>
    (digit ^ (crypto.getRandomValues(new Uint8Array(1))[0] & (15 >> (digit / 4)))).toString(16),
  );
const icon = (name, size = 18) =>
  `<svg class="i" style="--s:${size}px" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name] ?? ICONS.zap}</svg>`;
const STAR =
  '<svg class="star" viewBox="-9 -9 18 18" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><path d="M0-7.5V7.5M-6.5-3.75 6.5 3.75M-6.5 3.75 6.5-3.75"/></svg>';
const GROUPS = {
  done: ["Recently done", "check", "Done", "Nothing finished recently."],
  input: ["Needs my input", "message-circle-question-mark", "Input", "Nothing needs you right now."],
  working: ["Working", "loader", "Working", "No agent is working."],
  archive: ["Archive", "archive", "Archive", "The archive is empty."],
};
const HUES = {
  terminal: "#a684ff",
  "square-pen": "#05df72",
  eye: "#6bb0ff",
  search: "#00d3f2",
  globe: "#ed6aff",
  bot: "#9ae600",
  wrench: "#ffe45c",
};
const ARCHIVE_PAGE = 60;
const LIMITS_OLD = 120_000;

/** What stays on this phone. The words of a message that is not sent yet must survive everything. */
const KEPT = "slop-factory";
function saved() {
  try {
    return JSON.parse(localStorage.getItem(KEPT) ?? "{}");
  } catch {
    return {};
  }
}

const S = {
  project: "all",
  tab: "input",
  open: undefined,
  last: undefined,
  drafts: {},
  chips: {},
  models: {},
  ...saved(),
};
S.tab = "input";
S.open = undefined;
function keep() {
  const { project, last, drafts, chips, models, idea } = S;
  try {
    localStorage.setItem(KEPT, JSON.stringify({ project, last, drafts, chips, models, idea }));
  } catch {
    // A private tab keeps nothing, and works without it.
  }
}

const shell = new model.Shell();
const config = { providers: [], settings: {}, environment: "" };
let laptop;
let main, side;
let sideId;
let kind = null;
let forBox;
let fresh = { project: undefined };
let more = 0;
/** Answers to the open question, by request: the number of the question and what was picked. */
const answers = new Map();

/* ---------- Small helpers ---------- */

function fill(element, html) {
  if (element.told === html) return false;
  element.told = html;
  element.innerHTML = html;
  return true;
}

// Only measure when the list changes order or someone folds a section.
// Lay out at the final size immediately so scrolling still uses the real content.
function moveRows(element, update) {
  if (reducedMotion.matches || !element.rows) return update();
  const positions = () => {
    const result = new Map();
    for (const [key, { node }] of element.rows) {
      const { top, bottom } = node.getBoundingClientRect();
      if (bottom >= 0 && top <= innerHeight) result.set(key, top);
    }
    return result;
  };
  const before = positions();
  update();
  for (const { node } of element.rows.values()) node.slide?.cancel();
  for (const [key, top] of positions()) {
    const { node } = element.rows.get(key);
    const distance = before.has(key) ? before.get(key) - top : Infinity;
    if (distance === 0) continue;
    const from = Math.abs(distance) <= 80 ? { translate: "0 " + distance + "px" }
      : { opacity: 0, translate: "0 -40px" };
    node.slide = node.animate([from, { opacity: 1, translate: "0 0" }], fold);
  }
}

/** Brings the rows of an element up to date and leaves those alone that did not change. */
function patch(element, rows) {
  const known = element.rows ?? new Map();
  const next = new Map();
  let place = element.firstElementChild;
  for (const [name, html] of rows) {
    let key = name;
    while (next.has(key)) key += "+";
    let one = known.get(key);
    if (!one || one.html !== html) {
      const template = document.createElement("template");
      template.innerHTML = html;
      const node = template.content.firstElementChild;
      // Preserve focus and let the chevron rotate when only the fold state changes.
      if (one && node.hasAttribute("data-fold") && one.node.hasAttribute("data-fold") &&
          one.node.textContent === node.textContent && one.node.ariaExpanded !== node.ariaExpanded) {
        one.node.ariaExpanded = node.ariaExpanded;
        one.html = html;
      } else {
        if (one) {
          if (place === one.node) place = node;
          one.node.replaceWith(node);
        }
        one = { html, node };
      }
    }
    next.set(key, one);
    if (place === one.node) place = place.nextElementSibling;
    else element.insertBefore(one.node, place);
  }
  for (const [key, one] of known) if (!next.has(key)) one.node.remove();
  element.rows = next;
}

let toastTimer, undo;
function toast(words, back) {
  undo = back;
  $("toast").innerHTML =
    `<span class="grow">${esc(words)}</span>${back ? '<button type="button" data-do="undo">Undo</button>' : ""}`;
  $("toast").classList.add("on");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => $("toast").classList.remove("on"), back ? 5000 : 4000);
}

const command = (what, payload) =>
  net.ask("orchestration.dispatchCommand", { commandId: uuid(), ...payload }).catch((error) => {
    toast(`${what}. ${error.message}`);
    throw error;
  });
/** The same for what needs nothing afterwards. */
const tell = (what, payload) => void command(what, payload).catch(() => {});

/* ---------- Accounts and models ---------- */

const provider = (id) => config.providers.find((one) => one.instanceId === id);
const isClaude = (id) => provider(id)?.driver === "claudeAgent";
const logo = (id, size = 16) => {
  const driver = provider(id)?.driver;
  if (driver === "antigravity") {
    return `<img class="brand" src="/phone/gemini.svg" width="${size}" height="${size}" alt="Gemini">`;
  }
  const sign = { claudeAgent: "\ue001", codex: "\ue000", cursor: "\ue002" }[driver];
  if (!sign) return `<span class="muted">${icon("bot", size)}</span>`;
  return `<span class="brand" style="--s:${size}px;color:${isClaude(id) ? "var(--claude)" : "#fff"}">${sign}</span>`;
};

/** What an account is called: its email, then its own name and its plan. */
function titleOf(id) {
  const one = provider(id);
  const name = one?.displayName ?? id ?? "";
  const email = one?.auth?.email?.trim();
  const plan = (one?.auth?.label ?? "").replace(/ Subscription$/, "");
  if (!email) return [name, plan];
  return [email, email === name ? plan : [name, plan].filter(Boolean).join(" · ")];
}

const hidden = (id) => config.settings.providerModelPreferences?.[id]?.hiddenModels ?? [];
const modelsOf = (id) => (provider(id)?.models ?? []).filter((one) => !hidden(id).includes(one.slug));

/** The accounts that can work, in the order of the person. */
function accounts() {
  const list = (config.settings.accountPriority ?? []).map((one) => one.instanceId);
  const place = (one) => (list.includes(one.instanceId) ? list.indexOf(one.instanceId) : list.length);
  return config.providers
    .filter((one) => one.enabled === true && one.installed !== false && modelsOf(one.instanceId).length)
    .map((one, number) => [place(one), number, one])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1])
    .map(([, , one]) => one);
}

function usualModel(id) {
  const models = modelsOf(id);
  const found = models.find((one) => one.isDefault) ?? models[0];
  return found && { instanceId: id, model: found.slug };
}

/** An own size of the context belongs to the thread it was set in. */
function withoutSize(choice) {
  if (!Array.isArray(choice?.options)) return choice;
  return { ...choice, options: choice.options.filter((one) => one.id !== "contextLimit") };
}

/** The first account of the order that has something left, and is another one than this. */
function spareFor(choice, most) {
  for (const next of config.settings.accountPriority ?? []) {
    const one = provider(next.instanceId);
    const works = one?.enabled && one.installed !== false && one.auth?.status !== "unauthenticated";
    if (works && next.instanceId !== choice.instanceId && !model.isUsed(one, next.model, most, Date.now())) {
      if (one.driver !== provider(choice.instanceId)?.driver) return next;
      return { ...withoutSize(choice), instanceId: next.instanceId };
    }
  }
  return undefined;
}

/** What a new thread of a project starts with. */
function newModel(project) {
  const usable = (choice) => (choice && provider(choice.instanceId)?.enabled ? choice : undefined);
  const latest = [...shell.threads.values()].reduce(
    (a, b) => ((at(a?.createdAt) ?? 0) > (at(b.createdAt) ?? 0) ? a : b),
    undefined,
  );
  const first = accounts()[0];
  const wanted =
    usable(shell.project(project)?.defaultModelSelection) ??
    usable(config.settings.defaultModelSelection) ??
    usable(withoutSize(latest?.modelSelection)) ??
    (first && usualModel(first.instanceId));
  if (!wanted) return undefined;
  const nearly = model.isUsed(provider(wanted.instanceId), wanted.model, 95, Date.now());
  return (nearly && spareFor(wanted, 95)) || wanted;
}

function chosen(key) {
  if (key === "new") return S.models.new ?? newModel(fresh.project);
  return S.models[key] ?? shell.threads.get(key)?.modelSelection ?? shell.threads.get(S.open)?.modelSelection;
}

const entryOf = (choice) => provider(choice?.instanceId)?.models?.find((one) => one.slug === choice.model);
const effortOf = (choice) =>
  entryOf(choice)?.capabilities?.optionDescriptors?.find((option) => option.type === "select" && option.id !== "contextWindow");
function effortValue(choice, option) {
  const set = (Array.isArray(choice.options) ? choice.options : []).find((one) => one.id === option.id)?.value;
  return set ?? option.options?.find((one) => one.isDefault)?.id;
}
function modelWords(choice) {
  if (!choice) return ["No model", ""];
  const name = (entryOf(choice)?.name ?? choice.model).replace(/^(Claude |GPT-)/, "");
  const option = effortOf(choice);
  const value = option && effortValue(choice, option);
  return [name, option?.options?.find((one) => one.id === value)?.label ?? ""];
}

const warm = (used) => {
  const [low, high] = used <= 50 ? [[0, 188, 125], [255, 185, 0]] : [[255, 185, 0], [255, 100, 103]];
  const share = used <= 50 ? used / 50 : used / 50 - 1;
  return `rgb(${low.map((part, place) => Math.round(part + (high[place] - part) * share))})`;
};
const ring = (used) => `<span class="ring" style="--u:${used};--c:${warm(used)}"></span>`;

function chatUsage(choice) {
  const id = choice?.instanceId;
  const plan = provider(id)?.usageLimits;
  const name = titleOf(id)[0];
  const readings = model.readings(plan, Date.now());
  const windows = readings.map(({ name, used, left, resets }) =>
    `<span class="usage-window" title="${esc(name)}">${ring(used)}<strong>${used}%</strong>${left ? `<span class="muted" data-reset="${resets}">${left}</span>` : ""}</span>`,
  );
  const account = `<span class="usage-account"><span aria-hidden="true">${logo(id, 14)}</span><span class="muted cut" title="${esc(name)}">${esc(name)}</span></span>`;
  const status = windows.join("") || `<span class="muted cut">${esc(model.noLimits(plan))}</span>`;
  fill($("chat-usage"), plan ? account + status : '<span class="muted">Usage</span>');
  keepLimits(id);
}

/* ---------- Projects ---------- */

let glyphs;
const pictures = new Map();
/** Asks once for the address of a picture that the server signs, and draws again when it is there. */
function picture(key, resource) {
  if (!pictures.has(key) && net.connected) {
    pictures.set(key, "");
    net
      .ask("assets.createUrl", { resource })
      .then(({ relativeUrl }) => {
        pictures.set(key, /\/project-favicon-missing(?:$|[?#])/.test(relativeUrl) ? "" : relativeUrl);
        changed();
      })
      .catch(() => {});
  }
  return pictures.get(key);
}

const nameOf = (id) => (id === laptop ? "Home" : (shell.project(id)?.title ?? ""));

/** How good the connection is, as a dot beside the name of the project. */
let strength = "weak";
const signal = () =>
  `<i class="signal ${strength}" role="img" aria-label="${{ strong: "Strong", weak: "Weak", bad: "Bad" }[strength]} connection"></i>`;

function badge(id, size = 18) {
  const project = shell.project(id);
  if (id === "all") return `<span class="pi" style="--s:${size}px">${icon("layers", size)}</span>`;
  if (id === laptop || !project) return `<span class="pi" style="--s:${size}px">${icon("laptop", size)}</span>`;
  const style = `--s:${size}px;--p:${model.colorOf(project)}`;
  const letters = (text) => `<span class="pi letters" style="${style}">${esc(text)}</span>`;
  const own = project.projectIcon;
  if (own?.kind === "emoji") return `<span class="pi emoji" style="${style}">${esc(own.emoji)}</span>`;
  const text = own?.kind === "monogram" ? own.text : (own?.monogramText ?? own?.monogram);
  if (text) return letters(text);
  if (own?.kind === "lucide") {
    glyphs ??= fetch("/phone/lucide-names.txt")
      .then((answer) => answer.text())
      .then((lines) => {
        glyphs = new Map(lines.split("\n").map((line) => line.trim().split(" ")).map(([a, b]) => [a?.replaceAll("-", ""), b]));
        changed();
      })
      .catch(() => {});
    const code = glyphs instanceof Map && glyphs.get(own.name.replaceAll("-", ""));
    const sign = code ? `<i>&#x${code};</i>` : icon("folder-code", size);
    return `<span class="pi" style="${style}">${sign}</span>`;
  }
  const address = picture(`project ${project.workspaceRoot} ${project.faviconPath ?? ""}`, {
    _tag: "project-favicon",
    cwd: project.workspaceRoot,
    ...(project.faviconPath ? { path: project.faviconPath } : {}),
  });
  if (address) return `<span class="pi" style="${style}"><img alt="" src="${esc(address)}"></span>`;
  return letters(model.monogram(project.title));
}

function band(element, project) {
  const plainBand = project === "all" || project === laptop || !shell.project(project);
  element.className = `band${plainBand ? " all" : ""}`;
  element.style.setProperty("--p", plainBand ? "#a8aec9" : model.colorOf(shell.project(project)));
}

/* ---------- The list ---------- */

const sign = (letter) => `<i class="sign" data-s="${letter}"></i>`;
const timer = (since) => (since ? `<time data-from="${since}"></time>` : "");

function state(thread) {
  const now = model.status(thread);
  const line = (color, mark, words) =>
    `<span class="st" style="color:${color}">${mark}<span class="cut">${words}</span></span>`;
  const why = esc(thread.ending?.why?.trim() ?? "");
  const since = at(thread.activityRunStartedAt) ?? at(thread.latestRunStartedAt);
  switch (now) {
    case "approval":
      return line("var(--warn)", icon("shield-alert", 14), "Approval");
    case "input":
      return line("var(--input)", sign("?"), "Question for you");
    case "action":
      return line("var(--input)", sign("?"), "Action");
    case "request":
      return line("var(--input)", sign("?"), "Request");
    case "failed":
      return line("var(--err)", sign("!"), "Failed");
    case "limited":
      return line("var(--warn)", sign("!"), "Limited");
    case "stopped":
      return line("var(--input)", sign("!"), "Stopped");
    case "asks":
      return line("var(--input)", sign("?"), why || "Asks you");
    case "unfinished":
      return line("var(--input)", sign("!"), why || "Not finished");
    case "unchecked":
      return line("var(--input)", sign("?"), "Not checked");
    case "checking":
      return line("var(--muted)", icon("clock", 14), "Checking");
    case "waiting":
      return line("var(--muted)", icon("clock", 14), "Waiting");
    case "working":
      return line("var(--info)", icon("circle-dashed", 14), `Working ${timer(since)}`);
    case "preparing":
      return line("var(--info)", icon("circle-dashed", 14), `Preparing ${timer(since)}`);
    default:
      if (model.hasPlan(thread)) return line("var(--input)", sign("?"), "Plan ready");
      return `<time data-ago="${model.activeAt(thread)}"></time>`;
  }
}

function home() {
  if (S.project !== "all" && shell.loaded && !shell.project(S.project)) S.project = "all";
  const all = S.project === "all";
  const only = all ? undefined : S.project;
  band($("head"), S.project);
  const choice = newModel(only ?? laptop);
  const first = model.readings(provider(choice?.instanceId)?.usageLimits, Date.now())[0];
  const usage = choice
    ? `<button class="rings" data-do="usage" aria-label="AI usage">${logo(choice.instanceId, 15)}${first ? `${ring(first.used)}<span>${first.used}%</span>` : ""}</button>`
    : "";
  fill(
    $("head"),
    `<div><button class="switch" data-do="projects">${badge(S.project, 19)}<span class="cut">${esc(all ? "All projects" : nameOf(S.project))}</span>${signal()}${icon("chevron-down", 16)}</button><span class="grow"></span><button class="sq" data-do="ideas" aria-label="Ideas">${icon("lightbulb", 20)}</button>${usage}</div>`,
  );
  const lists = Object.fromEntries(model.GROUPS.map((name) => [name, shell.inGroup(name, only)]));
  const [name, sign_, , empty] = GROUPS[S.tab];
  const list = lists[S.tab];
  const most = ARCHIVE_PAGE + more;
  $("group").style.setProperty("--g", `var(--${S.tab})`);
  const rows = [[`head ${S.tab}`, `<h2>${icon(sign_, 17)}${name}<span>${shell.loaded ? list.length : ""}</span></h2>`]];
  for (const thread of list.slice(0, most)) {
    const where = all
      ? `${badge(thread.projectId, 14)}<span class="of cut">${esc(nameOf(thread.projectId))}</span>`
      : `${logo(thread.modelSelection?.instanceId, 13)}<span class="of cut">${esc(titleOf(thread.modelSelection?.instanceId)[0])}</span>`;
    const isNew = model.isUnread(thread) && S.tab !== "archive" && S.tab !== "working";
    rows.push([
      thread.id,
      `<button class="row${isNew ? " new" : ""}${thread.id === S.last ? " last" : ""}" data-open="${esc(thread.id)}"><b class="cut">${esc(thread.title || "New thread")}</b><span class="sub">${where}<span>·</span>${state(thread)}</span></button>`,
    ]);
  }
  if (!list.length) rows.push(["empty", `<div class="empty">${shell.loaded ? empty : "Loading…"}</div>`]);
  if (list.length > most) rows.push(["more", `<button class="always" data-do="more">Show more</button>`]);
  const group = $("group");
  const sameList = group.project === S.project && group.tab === S.tab && group.loaded;
  const keys = group.rows && [...group.rows.keys()];
  const draw = () => patch(group, rows);
  if (!S.open && sameList && (keys.length !== rows.length || rows.some(([key], i) => key !== keys[i])))
    moveRows(group, draw);
  else draw();
  group.project = S.project;
  group.tab = S.tab;
  group.loaded = shell.loaded;
  const bar = $("tabs");
  if (!bar.children.length) {
    bar.innerHTML = model.GROUPS.map((one) => {
      const [title, mark, short] = GROUPS[one];
      return `<button role="tab" aria-label="${title}" aria-selected="${one === S.tab}" data-tab="${one}" style="--g:var(--${one})"><span>${icon(mark, 19)}<em>${lists[one].length || ""}</em></span>${short}</button>`;
    }).join("");
  }
  for (const button of bar.children) {
    const name = button.dataset.tab;
    button.setAttribute("aria-selected", String(name === S.tab));
    const count = button.querySelector("em");
    const value = String(lists[name].length || "");
    if (count.textContent !== value) {
      count.textContent = value;
      if (value && !S.open) appear(count);
    }
  }
  tick();
}

/* ---------- A conversation ---------- */

const recentTalks = new Map();

class Talk {
  constructor(id, element, painted) {
    Object.assign(this, { id, element, painted });
    this.open = new model.Conversation();
    const cached = recentTalks.get(id);
    if (cached) {
      this.preview = new model.Conversation();
      this.preview.apply(cached);
      this.ready = true;
    }
    this.opened = new Set();
    /** Messages that were sent and that the server has not shown yet. */
    this.pending = [];
    this.words = new Map();
    this.instant = new WeakSet();
    this.reveals = new Map();
    this.motion = reducedMotion;
    this.stick = true;
    element.rows = undefined;
    element.innerHTML = "";
    element.onscroll = () => {
      const left = element.scrollHeight - element.clientHeight - element.scrollTop;
      this.stick = left < 70;
      if (element.scrollTop < 500) this.older();
    };
    this.follow();
  }

  follow() {
    this.end?.();
    if (!this.id) return this.changed();
    const payload = { threadId: this.id, acceptBoundedSnapshot: true, phoneSnapshot: true, acceptTextDeltas: true };
    this.end = net.follow(
      "orchestration.subscribeThread",
      payload,
      (change) => {
        const wasLoaded = this.open.loaded;
        if (!this.open.apply(change)) return this.follow();
        if (change.kind === "snapshot") {
          this.preview = undefined;
          for (const reveal of this.reveals.values()) reveal.finish();
          this.reveals.clear();
          for (const item of this.open.items) this.instant.add(item);
          recentTalks.delete(this.id);
          recentTalks.set(this.id, change);
          if (recentTalks.size > 6) recentTalks.delete(recentTalks.keys().next().value);
        }
        this.changed(!wasLoaded && this.open.loaded);
      },
      (error) => error.message !== LOST && !this.closed && toast(error.message),
    );
    this.changed();
  }

  close() {
    this.closed = true;
    clearTimeout(this.timer);
    this.arrival?.cancel();
    cancelAnimationFrame(this.frame);
    this.reveals.clear();
    this.end?.();
    this.element.onscroll = null;
  }

  /** Draws soon, and not for each letter of a reply. */
  changed(firstSnapshot = false) {
    if (firstSnapshot) {
      clearTimeout(this.timer);
      this.timer = undefined;
    }
    if (this.timer || this.closed) return;
    const wait = firstSnapshot ? 0 : Math.max(0, 90 - (Date.now() - (this.drawn ?? 0)));
    this.timer = setTimeout(() => {
      this.timer = undefined;
      if (this.closed) return;
      this.drawn = Date.now();
      this.paint();
    }, wait);
  }

  async older() {
    const cursor = this.open.history;
    if (!cursor || this.asking || !net.connected || !this.open.loaded) return;
    this.asking = true;
    try {
      const address = `/api/orchestration/threads/${encodeURIComponent(this.id)}/history?view=phone&cursor=${encodeURIComponent(cursor)}`;
      const answer = await fetch(address, { headers: { "x-t3-orchestration-protocol": "2" } });
      if (!answer.ok) throw new Error("Older messages could not be read.");
      const page = await answer.json();
      if (this.closed || this.open.history !== cursor) return;
      const { element } = this;
      const before = element.scrollHeight - element.scrollTop;
      const first = this.open.items[0];
      this.open.addOlder(page);
      for (const item of this.open.items) {
        if (item === first) break;
        this.instant.add(item);
      }
      this.stick = false;
      this.paint();
      element.scrollTop = element.scrollHeight - before;
    } catch (error) {
      if (!this.closed) toast(error.message);
      await new Promise((done) => setTimeout(done, 5000));
    } finally {
      this.asking = false;
    }
  }

  markdown(item, text) {
    const known = this.words.get(item.id);
    if (known?.text === text) return known.html;
    const html = markdown(text);
    this.words.set(item.id, { text, html });
    return html;
  }

  paint(folding = false) {
    const { element } = this;
    const open = this.preview ?? this.open;
    const { items } = open;
    const root = shell.project(open.thread?.projectId)?.workspaceRoot;
    const accent = isClaude(open.thread?.modelSelection?.instanceId) ? "var(--claude)" : "var(--info)";
    const visible = model.rows(open, this.opened);
    const rows = visible.map((row) => [row.key, this.html(row, items, root, accent)]);
    this.pending = this.pending.filter(
      ({ id }) => !items.some((item) => item.messageId === id) && ![...open.runs.values()].some((run) => run.userMessageId === id),
    );
    for (const one of this.pending)
      rows.push([`sent ${one.id}`, `<div class="me waits"><p>${plain(one.text)}</p></div>`]);
    const loading = this.id && !open.loaded;
    if (!rows.length) {
      if (loading) rows.push(["loading", '<p class="chat-loading" role="status">Loading…</p>']);
      else if (this !== main)
        rows.push(["hint", '<p class="hint">Ask a side question without interrupting this thread. Tap <strong>Add to chat</strong> to attach the conversation to your next message.</p>']);
    }
    const before = element.rows;
    const heights = new Map();
    if (!this.motion.matches && this.ready && !this.preview) {
      for (const [key, html] of rows) {
        const old = before?.get(key);
        if (old && old.html !== html && !this.reveals.has(key) && old.node.classList.contains("ai"))
          heights.set(key, old.node.getBoundingClientRect().height);
      }
    }
    patch(element, rows);
    if (before && this.ready && !this.preview && !folding && !this.motion.matches) {
      for (const { kind, key, place } of visible) {
        if (before.has(key) || this.instant.has(items[place])) continue;
        if (kind === "entry" || kind === "failure" || kind === "live") appear(element.rows.get(key).node);
      }
    }
    this.reveal(visible, items, before, heights);
    if (open.loaded && !this.ready) {
      this.ready = true;
      if (!this.motion.matches)
        this.arrival = element.animate([{ opacity: 0 }, { opacity: 1 }], {
          duration: 100,
          easing: "cubic-bezier(0.4, 0, 0.2, 1)",
        });
    }
    if (this.stick) element.scrollTop = element.scrollHeight;
    tick();
    this.painted();
  }

  reveal(rows, items, before, heights) {
    const now = performance.now() / 1000;
    const next = new Map();
    for (const { key, kind, place } of rows) {
      if (kind !== "text") continue;
      const node = this.element.rows.get(key)?.node;
      if (!node) continue;
      const active = this.reveals.get(key);
      const old = before?.get(key)?.node;
      if (node === old) {
        if (active) next.set(key, active);
      } else if (!this.motion.matches && this.ready && !this.preview && !this.instant.has(items[place])) {
        const baseline = active ?? (old && { text: old.textContent, height: heights.get(key) });
        const reveal = new ReplyReveal(node, baseline, now);
        if (reveal.parts.length) next.set(key, reveal);
      }
      this.instant.add(items[place]);
    }
    this.reveals = next;
    if (next.size && this.frame === undefined) this.frame = requestAnimationFrame(this.animate);
  }

  animate = (time) => {
    this.frame = undefined;
    for (const [key, reveal] of this.reveals) {
      if (this.motion.matches) reveal.finish();
      else if (reveal.frame(time / 1000)) continue;
      this.reveals.delete(key);
    }
    if (this.stick) this.element.scrollTop = this.element.scrollHeight;
    if (this.reveals.size) this.frame = requestAnimationFrame(this.animate);
  };

  html(row, items, root, accent) {
    const item = items[row.place];
    const line = (name, words, inset) =>
      `<span style="color:${HUES[name] ?? "#b1b9f9"}">${icon(name, 15)}</span><span class="grow">${words}</span>`;
    switch (row.kind) {
      case "person": {
        const label = model.delivery(items, row.place);
        const now =
          item.status === "pending" && item.runId && label === "Read at the next step"
            ? `<button data-now="${esc(item.runId)}">Read now</button>`
            : "";
        const files = (item.attachments ?? []).map((file) => {
          const address = file.type === "image" && picture(`file ${file.id}`, { _tag: "attachment", attachmentId: file.id });
          return address
            ? `<img alt="${esc(file.name)}" src="${esc(address)}">`
            : `<small>${esc(file.name ?? "File")}</small>`;
        });
        const words = item.text?.trim() ? `<p>${plain(item.text)}</p>` : "";
        return `<div class="me">${label ? `<small${item.status === "failed" ? ' class="bad"' : ""}>${label}${now}</small>` : ""}${files.join("")}${words}</div>`;
      }
      case "text":
        return `<div class="ai">${this.markdown(item, item.text)}</div>`;
      case "failure":
        return `<div class="oops">${icon("circle-alert", 18)}<span class="grow">${esc(errorWords(item.failure?.message || item.text || item.message))}</span></div>`;
      case "fold":
        return `<button class="fold" data-fold="${esc(row.key)}" aria-expanded="${row.open}"><span style="color:${accent};display:flex">${STAR}</span>${esc(row.label)}${icon("chevron-right", 15)}</button>`;
      case "group": {
        const [name, words] = model.summary(row.places.map((place) => items[place]));
        const [begin, ...rest] = words.split(" ");
        return `<button class="step" data-fold="${esc(row.key)}" aria-expanded="${row.open}">${line(name, `<b>${esc(begin)}</b> ${esc(rest.join(" "))}`)}${icon("chevron-right", 15)}</button>`;
      }
      case "live": {
        return `<div class="live" style="--a:${accent}">${STAR}<span data-word="${esc(row.run)}" data-since="${row.since ?? Date.now()}"></span><time data-long="${row.since ?? Date.now()}"></time></div>`;
      }
      default: {
        if (item.type === "proposed_plan" && item.markdown)
          return `<div class="ai plan">${this.markdown(item, item.markdown)}</div>`;
        const [name, words] = model.describe(item, root);
        const [begin, ...rest] = words.split(" ");
        let shown = item.type === "file_change" ? `<b>${esc(begin)}</b> ${esc(rest.join(" "))}` : esc(words);
        if (item.type === "user_input_request" && model.answerOf(item)) shown += `<br><b>${esc(model.answerOf(item))}</b>`;
        if (item.type === "run_interrupt_result" && item.message) shown += `<br>${esc(item.message)}`;
        return `<div class="step${row.inset ? " inset" : ""}"><span style="color:${HUES[name] ?? "#b1b9f9"}">${icon(name, 15)}</span><span class="grow few">${shown}</span></div>`;
      }
    }
  }
}

/** The words of an error, also when they are inside of JSON. */
function errorWords(text) {
  try {
    return JSON.parse(text)?.error?.message ?? text;
  } catch {
    return text || "The agent failed.";
  }
}

/* ---------- What stands above the message box ---------- */

const TITLES = {
  command: "Command approval",
  "file-read": "File read approval",
  "file-change": "File change approval",
  "apply-patch": "File change approval",
  "mcp-elicitation": "App access approval",
};

function dock() {
  const { open } = main;
  const request = open.request();
  const isQuestion = request?.kind === "user_input";
  let html = "";
  if (isQuestion) html = questionCard(open, request);
  else if (request) {
    const prompt = open.entryOf(request)?.prompt ?? "";
    html = `<div class="approve"><h3>${icon("shield", 17)}${TITLES[request.kind] ?? "App permission approval"}</h3>${prompt ? `<pre>${esc(prompt)}</pre>` : ""}<div class="two"><button class="btn" data-decide="decline">Decline</button><button class="btn go" data-decide="accept">Approve</button></div><button class="always" data-decide="acceptForSession">Always allow this session</button></div>`;
  } else if (open.limit()) html = limitCard(open, open.limit());
  const queued = open.queued();
  if (queued.length) {
    const rows = queued.map(
      (run) =>
        `<div><span class="grow cut">${esc(open.messages.get(run.userMessageId) ?? "Message")}</span><button class="sq" data-start="${esc(run.id)}" aria-label="Send now">${icon("arrow-up", 17)}</button><button class="sq" data-cancel="${esc(run.id)}" aria-label="Remove">${icon("x", 17)}</button></div>`,
    );
    html = `<div class="queue">${rows.join("")}</div>${html}`;
  }
  if (fill($("dock"), html) && html) appear($("dock"));
  refresh("mainbox");
}

function questionCard(open, request) {
  const questions = open.questions(request);
  const mine = answers.get(request.id) ?? { number: 0, picked: {}, sent: false };
  answers.set(request.id, mine);
  const question = questions[mine.number];
  if (!question) return "";
  const picked = mine.picked[question.id] ?? [];
  const count = questions.length > 1 ? `${mine.number + 1}/${questions.length}` : "";
  const cross = open.canDismiss(request)
    ? `<button class="sq" data-do="dismiss" aria-label="Dismiss the question">${icon("x", 17)}</button>`
    : "";
  const options = (question.options ?? []).map(
    (option, place) =>
      `<button class="opt" data-answer="${place}" aria-pressed="${picked.includes(option.label)}"><i></i><span class="grow"><b>${esc(option.label)}</b>${option.description ? `<span>${esc(option.description)}</span>` : ""}</span></button>`,
  );
  const next = question.multiSelect
    ? `<button class="btn go" data-do="answered"${picked.length ? "" : " disabled style=opacity:.5"}>${mine.number + 1 < questions.length ? "Next" : "Send answer"}</button>`
    : "";
  return `<div class="ask"><small><span class="grow">${esc(question.header ?? "Question")}</span>${count}${cross}</small><p>${esc(question.question)}</p>${options.join("")}${next}</div>`;
}

function limitCard(open, limit) {
  const thread = shell.threads.get(main.id) ?? open.thread;
  const choice = chosen(main.id);
  const resets = at(limit.failure?.resetAt);
  const known = thread?.limitRecovery ?? {};
  const resumes = known.autoResume && known.runId === limit.runId && known.resetAt === limit.failure?.resetAt;
  const passed = resets !== null && resets <= Date.now();
  const spare = spareFor(choice, 100);
  const when = resets === null ? "Nobody knows when it resets." : passed ? "It has reset." : `It resets in <time data-left="${resets}"></time>.`;
  const other = spare ? `${titleOf(spare.instanceId)[0]}` : "";
  const buttons = [];
  if (passed || resets === null) buttons.push(`<button class="btn" data-do="goon">Resume now</button>`);
  else buttons.push(`<button class="btn" data-do="resume">${resumes ? "Do not wait" : "Go on at the reset"}</button>`);
  if (spare) buttons.push(`<button class="btn go" data-do="switch">Use another account</button>`);
  const words = [resumes && !passed ? `It goes on by itself in <time data-left="${resets}"></time>.` : when];
  if (spare) words.push(`${esc(other)} has something left.`);
  return `<div class="approve"><h3>${icon("gauge", 17)}Usage limit reached</h3><p>${words.join(" ")}</p><div class="two">${buttons.join("")}</div></div>`;
}

/* ---------- Message boxes ---------- */

/** Which draft a box holds, and the conversation it belongs to. */
const boxes = {
  mainbox: () => ({ key: boxKey(), thread: S.open, talk: main }),
  sidebox: () => ({ key: `side:${S.open}`, thread: sideId, talk: side }),
  newbox: () => ({ key: "new", thread: undefined, talk: undefined }),
};
/** The words of an answer are no message of the thread. */
function boxKey() {
  const request = main?.open.request();
  return request?.kind === "user_input" ? `answer:${request.id}` : S.open;
}
const modelKey = (place) => ({ mainbox: S.open, sidebox: sideId ?? `side:${S.open}`, newbox: "new" })[place];

const draftPhotos = new Map();
const PHOTO_LIMIT = 10 * 1024 * 1024;
const photoTypes = new Set(["image/gif", "image/jpeg", "image/png", "image/webp"]);

function photosChanged(key) {
  for (const place of Object.keys(boxes)) {
    if ($(place)?.querySelector("textarea")?.dataset.key === key) refresh(place);
  }
}

function addPhotos(place, files) {
  if (place === "mainbox" && main?.open.request()) return false;
  const images = [...files].filter((file) => file.type.startsWith("image/") || /\.(heic|heif|avif|jpe?g|png|webp|gif)$/i.test(file.name));
  if (!images.length) return false;
  const { key } = boxes[place]();
  const photos = draftPhotos.get(key) ?? [];
  draftPhotos.set(key, photos);
  for (const file of images) {
    if (photos.length >= 100) {
      toast("A message can have up to 100 photos.");
      break;
    }
    const photo = { key: uuid(), file, url: URL.createObjectURL(file) };
    photos.push(photo);
    void uploadPhoto(key, photo);
  }
  return true;
}

async function photoBody(photo) {
  if (photoTypes.has(photo.file.type) && photo.file.size <= PHOTO_LIMIT) return photo.file;
  const image = new Image();
  image.src = photo.url;
  await image.decode();
  const scale = Math.min(1, 2048 / Math.max(image.naturalWidth, image.naturalHeight));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
  const context = canvas.getContext("2d");
  context.fillStyle = "#fff";
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.87));
  if (!blob || blob.size > PHOTO_LIMIT) throw Error("Choose a smaller photo.");
  const name = photo.file.name.replace(/\.[^.]+$/, "") || "Photo";
  return new File([blob], `${name}.jpg`, { type: blob.type });
}

function deleteUpload(id) {
  if (id) void net.ask("attachments.delete", { attachmentId: id }).catch(() => {});
}

async function uploadPhoto(key, photo) {
  const present = () => draftPhotos.get(key)?.includes(photo);
  photo.state = "uploading";
  photosChanged(key);
  try {
    const file = await photoBody(photo);
    if (!present()) return;
    const info = { type: "image", name: (file.name.trim() || "Photo").slice(0, 255), mimeType: file.type, sizeBytes: file.size };
    const { attachmentId, relativeUrl } = await net.ask("attachments.createUploadUrl", info);
    if (!present()) return;
    const sent = await fetch(relativeUrl, { method: "POST", body: file });
    if (!sent.ok) throw Error("The upload did not finish.");
    if (!present()) return deleteUpload(attachmentId);
    photo.attachment = { ...info, id: attachmentId };
    photo.state = "ready";
  } catch {
    photo.state = "failed";
  }
  if (present()) photosChanged(key);
}

function showPhotos(element, photos) {
  const strip = element.querySelector(".draft-photos");
  const previous = strip.childElementCount;
  fill(strip, photos.map((photo) => {
    const name = esc(photo.file.name || "Photo");
    const state = photo.state === "uploading"
      ? '<span role="status">Uploading…</span>'
      : photo.state === "failed"
        ? `<button class="sq" data-retry-photo="${photo.key}" aria-label="Retry photo upload" title="Retry upload">${icon("refresh-cw", 15)}</button>`
        : "";
    return `<div class="draft-photo"><img src="${esc(photo.url)}" alt=""><span class="cut" title="${name}">${name}</span>${state}<button class="sq" data-remove-photo="${photo.key}" aria-label="Remove photo">${icon("x", 15)}</button></div>`;
  }).join(""));
  for (let i = previous; i < photos.length; i++) appear(strip.children[i]);
}

function box(place, hint) {
  $(place).innerHTML =
    `<div class="chips"></div><div class="draft-photos"></div><div class="slash" aria-label="Slash commands" hidden></div><textarea rows="1" aria-label="Message" enterkeyhint="enter" placeholder="${esc(hint)}"></textarea><div class="tools"><input type="file" accept="image/*" multiple hidden><button class="sq" data-photos="${place}" aria-label="Add photos">${icon("plus", 20)}</button><span class="grow"></span><button class="model" data-model="${place}"></button><button class="send" data-send="${place}" aria-label="Send"><i></i></button></div>`;
  const text = $(place).querySelector("textarea");
  const picker = $(place).querySelector('input[type="file"]');
  picker.onchange = () => {
    addPhotos(place, picker.files);
    picker.value = "";
  };
  text.onpaste = (event) => {
    const data = event.clipboardData;
    if (!data) return;
    const files = data.files.length ? data.files : [...data.items].map((item) => item.getAsFile()).filter(Boolean);
    if (addPhotos(place, files)) event.preventDefault();
  };
  text.oninput = () => {
    S.drafts[text.dataset.key] = text.value;
    if (!text.value) delete S.drafts[text.dataset.key];
    keep();
    size(text);
    refresh(place);
  };
  refresh(place);
}

const OWN_SLASH = {
  model: "Switch response model",
  btw: "Ask a side question",
  side: "Ask a side question",
  fork: "Fork from the last response",
};

function slashMenu(place, element, text, choice, request) {
  const menu = element.querySelector(".slash");
  const prefix = /^\/([\w-]*)$/.exec(text)?.[1]?.toLowerCase();
  if (request || prefix === undefined) {
    menu.hidden = true;
    return;
  }
  const commands = new Map();
  for (const [name, description] of Object.entries(OWN_SLASH)) {
    if (place === "mainbox" || name === "model") commands.set(name, description);
  }
  for (const { name, description } of provider(choice?.instanceId)?.slashCommands ?? []) {
    if (/^[\w-]+$/.test(name) && !commands.has(name)) commands.set(name, description);
  }
  const matches = [...commands].filter(([name]) => name.toLowerCase().startsWith(prefix));
  menu.hidden = !matches.length;
  fill(menu, matches.map(([name, description]) =>
    `<button type="button" data-slash="${esc(name)}"><b>/${esc(name)}</b><span class="cut">${esc(description ?? "")}</span></button>`,
  ).join(""));
}

function size(text) {
  const previous = text.style.height;
  const height = previous && text.offsetHeight;
  text.resizeMotion?.cancel();
  text.style.height = "auto";
  const next = Math.min(130, text.scrollHeight);
  if (!next) return;
  text.style.height = next + "px";
  if (previous && height !== next && !reducedMotion.matches)
    text.resizeMotion = text.animate({ height: [height + "px", next + "px"] }, { duration: 130, easing: popup });
}

const isBusy = (talk) => !!talk?.open.liveRun() || (!!talk?.id && model.isRunning(shell.threads.get(talk.id) ?? {}));

/** Brings the parts of a box up to date that depend on the thread, and leaves its text alone. */
function refresh(place) {
  const element = $(place);
  const text = element?.querySelector("textarea");
  if (!text) return;
  const { key, talk } = boxes[place]();
  if (text.dataset.key !== key) {
    text.dataset.key = key;
    text.value = S.drafts[key] ?? "";
    size(text);
  }
  const request = place === "mainbox" ? talk?.open.request() : undefined;
  if (place === "mainbox")
    text.placeholder = !request ? "Ask anything" : request.kind === "user_input" ? "Or type your own answer" : "Tell it what to do instead";
  const chip = place === "mainbox" && S.chips[S.open];
  const photos = request ? [] : (draftPhotos.get(key) ?? []);
  showPhotos(element, photos);
  element.querySelector("[data-photos]").hidden = !!request;
  fill(
    element.querySelector(".chips"),
    chip
      ? `<span class="tag">${icon("messages-square", 14)}<span class="cut">${esc(chip.label)}</span><button class="sq" data-do="unchip" aria-label="Remove">${icon("x", 15)}</button></span>`
      : "",
  );
  const choice = chosen(modelKey(place));
  slashMenu(place, element, text.value, choice, request);
  const [name, effort] = modelWords(choice);
  fill(element.querySelector(".model"), `${logo(choice?.instanceId, 15)}<span class="cut" style="color:#fff">${esc(name)}</span><span>${esc(effort)}</span>`);
  if (place === "mainbox") chatUsage(choice);
  const full = !!text.value.trim() || !!chip || photos.length > 0;
  const does = full || !talk || request ? "send" : isBusy(talk) ? "stop" : talk.open.canGoOn() && !talk.open.limit() ? "play" : "send";
  const button = element.querySelector(".send");
  const changedAction = button.dataset.does && button.dataset.does !== does;
  button.dataset.does = does;
  button.classList.toggle("idle", does === "send" && !full);
  button.setAttribute("aria-label", { send: "Send", stop: "Stop", play: "Go on" }[does]);
  if (changedAction && !reducedMotion.matches)
    button.firstElementChild.animate({ scale: [0.7, 1], opacity: [0.4, 1] }, colors);
  fill(button.firstElementChild, { send: icon("arrow-up", 19), stop: '<span class="stop"></span>', play: icon("play", 16) }[does]);
}

/** Takes the words out of a box. The function it gives puts them back in front of what was typed since. */
function take(place, withPhotos = true) {
  const { key } = boxes[place]();
  const text = S.drafts[key] ?? "";
  const chip = place === "mainbox" ? S.chips[S.open] : undefined;
  const thread = S.open;
  const photos = withPhotos ? (draftPhotos.get(key) ?? []) : [];
  if (withPhotos) draftPhotos.delete(key);
  delete S.drafts[key];
  if (chip) delete S.chips[thread];
  redraw(place);
  return {
    text: text.trim(),
    chip,
    attachments: photos.map((photo) => photo.attachment),
    done() {
      for (const photo of photos) URL.revokeObjectURL(photo.url);
    },
    back() {
      S.drafts[key] = [text, S.drafts[key]].filter(Boolean).join("\n\n");
      if (chip) S.chips[thread] = chip;
      if (photos.length) draftPhotos.set(key, [...photos, ...(draftPhotos.get(key) ?? [])]);
      redraw(place);
    },
  };
}
function redraw(place) {
  keep();
  const text = $(place)?.querySelector("textarea");
  if (text) delete text.dataset.key;
  refresh(place);
}

async function dispatch(talk, thread, words, choice, taken) {
  const id = uuid();
  const label = taken?.chip?.label.replace(/[[\]\\]/g, " ").split(/\s+/).join(" ").trim();
  const context = taken?.chip && `thread_${taken.chip.id}`;
  const text = context ? `${words ? `${words} ` : ""}[${label}](t3-context://v1/thread/${context})` : words;
  const queued = config.settings.followUpBehavior === "queue" && isBusy(talk);
  const payload = {
    type: "message.dispatch",
    commandId: uuid(),
    threadId: thread,
    createdBy: "user",
    creationSource: "web",
    messageId: id,
    text,
    attachments: taken?.attachments ?? [],
    modelSelection: choice,
    ...(queued
      ? { dispatchMode: { type: "queue_after_active" }, explicitQueue: true }
      : { dispatchMode: { type: "start_immediately" }, deliveryIntent: "auto" }),
  };
  if (model.titleFrom(words)) payload.titleSeed = model.titleFrom(words);
  if (context)
    payload.context = {
      version: 1,
      records: [
        { version: 1, kind: "thread", contextId: context, label, title: label, environmentId: config.environment, threadId: taken.chip.id },
      ],
    };
  talk.pending.push({ id, text });
  talk.stick = true;
  talk.changed();
  try {
    await net.ask("orchestration.dispatchCommand", payload);
    delete S.models[thread];
    keep();
  } catch (error) {
    talk.pending = talk.pending.filter((one) => one.id !== id);
    talk.changed();
    throw error;
  }
}

function photoProblem(photos) {
  if (photos.some((photo) => photo.state === "uploading")) return "Wait for the photos to finish uploading.";
  if (photos.some((photo) => photo.state === "failed")) return "Retry or remove the photos that did not upload.";
  if (photos.reduce((size, photo) => size + photo.attachment.sizeBytes, 0) > 8 * PHOTO_LIMIT)
    return "Photos in one message can total up to 80 MB.";
}

async function send(place) {
  const { key, talk, thread } = boxes[place]();
  const does = $(place).querySelector(".send").dataset.does;
  if (does === "stop") return tell("The reply could not be stopped", { type: "thread.stop", threadId: thread });
  if (does === "play") return goOn();
  const words = (S.drafts[key] ?? "").trim();
  const chip = place === "mainbox" && S.chips[S.open];
  const request = place === "mainbox" ? talk?.open.request() : undefined;
  if (!request && words === "/model") {
    delete S.drafts[key];
    redraw(place);
    return TAPS.model(place);
  }
  const btw = !request && place === "mainbox" && /^\/(btw|side)(\s|$)/.test(words);
  const photos = request || btw ? [] : (draftPhotos.get(key) ?? []);
  if (!words && !chip && !photos.length) return;
  if (!net.connected) return toast("Not connected, so nothing was sent. Your text is still here.");
  if (talk?.id && !talk.open.loaded) return toast("The chat is still loading. Your text is still here.");
  if (!request && place === "mainbox" && words === "/fork") return forkFromPhone(talk, key);
  if (place === "sidebox") return ask();
  const problem = photoProblem(photos);
  if (problem) return toast(problem);
  if (place === "newbox") return launch();
  if (request?.kind === "user_input") {
    const mine = answers.get(request.id);
    const question = talk.open.questions(request)[mine?.number ?? 0];
    if (!mine || !question || mine.sent) return;
    mine.picked[question.id] = [words];
    take(place, false);
    return answer(request, mine);
  }
  if (btw) {
    const question = words.replace(/^\/\w+\s*/, "");
    const sideKey = `side:${S.open}`;
    if (question && (S.drafts[sideKey] || draftPhotos.get(sideKey)?.length)) {
      pullTo(true);
      return toast("Btw already has a draft. Your new question is still in the main chat.");
    }
    delete S.drafts[key];
    if (question) S.drafts[sideKey] = question;
    redraw(place);
    pullTo(true);
    if (question) return ask();
    focusSide();
    return;
  }
  const taken = take(place, !request);
  try {
    if (request)
      await command("The answer did not reach the agent", { ...respond(request), decision: "decline", feedback: words });
    else await dispatch(talk, thread, words, chosen(thread), taken);
    taken.done();
  } catch (error) {
    taken.back();
    if (!request) toast(`The message was not sent. ${error.message}`);
  }
}

const forking = new Set();
async function forkFromPhone(talk, key) {
  if (forking.has(key)) return;
  const run = talk?.open.newest((run) => !!run.completedAt);
  if (!run) return toast("There is no finished response to fork from yet.");
  const target = uuid();
  forking.add(key);
  try {
    await command("The thread could not be forked", {
      type: "thread.fork",
      createdBy: "user",
      creationSource: "web",
      sourceThreadId: talk.id,
      targetThreadId: target,
      sourcePoint: { type: "run", runId: run.id },
    });
    if (S.drafts[key]?.trim() === "/fork") delete S.drafts[key];
    keep();
    if (S.open === talk.id) openThread(target);
  } catch {
    // The command reports the error and the draft stays available.
  } finally {
    forking.delete(key);
  }
}

const respond = (request) => ({ type: "runtime-request.respond", threadId: S.open, requestId: request.id });

/** Goes to the next question, or sends all answers after the last one. */
function answer(request, mine) {
  const { open } = main;
  const questions = open.questions(request);
  if (mine.number + 1 < questions.length) {
    mine.number++;
    return dock();
  }
  if (mine.sent) return;
  mine.sent = true;
  const all = questions.map((question) => {
    const picked = mine.picked[question.id] ?? [];
    return [question.id, question.multiSelect ? picked : (picked[0] ?? "")];
  });
  dock();
  command("The answer did not reach the agent", { ...respond(request), answers: Object.fromEntries(all) }).catch(() => {
    mine.sent = false;
  });
}

function pick(place) {
  const { open } = main;
  const request = open.request();
  const mine = answers.get(request?.id);
  const question = mine && open.questions(request)[mine.number];
  if (!question || mine.sent) return;
  const { label } = question.options[place];
  if (!question.multiSelect) {
    mine.picked[question.id] = [label];
    dock();
    return answer(request, mine);
  }
  const picked = mine.picked[question.id] ?? [];
  mine.picked[question.id] = picked.includes(label) ? picked.filter((one) => one !== label) : [...picked, label];
  dock();
}

/** Goes on with a reply that was stopped or ended at a limit, and with the messages behind it. */
async function goOn(choice) {
  const { id, open } = main;
  const run = open.unfinished();
  const release = () => tell("The messages still wait", { type: "queue.resume", threadId: id });
  if (!run) return release();
  const waits = open.holdsQueue();
  await command("The reply did not go on", {
    type: "message.dispatch",
    threadId: id,
    createdBy: "user",
    creationSource: "web",
    messageId: uuid(),
    text: "",
    attachments: [],
    modelSelection: choice ?? chosen(id),
    manualContinuationOfRunId: run,
    dispatchMode: { type: "start_immediately" },
    deliveryIntent: "auto",
  })
    .then(() => waits && release())
    .catch(() => {});
}

async function launch() {
  const project = fresh.project;
  const choice = chosen("new");
  if (!choice) return toast("Enable an account first.");
  const taken = take("newbox");
  const id = uuid();
  const title = model.titleFrom(taken.text);
  closeSheet();
  try {
    const { threadId } = await net.ask("orchestration.launchThread", {
      commandId: uuid(),
      creationSource: "web",
      threadId: id,
      projectId: project,
      title,
      generateTitle: true,
      modelSelection: choice,
      runtimeMode: config.settings.defaultRuntimeMode ?? "full-access",
      interactionMode: "default",
      workspaceStrategy: { type: "root" },
      initialMessage: { messageId: uuid(), text: taken.text, attachments: taken.attachments },
    });
    taken.done();
    delete S.models.new;
    keep();
    if (!shell.threads.has(threadId)) shell.threads.set(threadId, { id: threadId, projectId: project, title, modelSelection: choice });
    if (!S.open && !kind) {
      S.tab = "working";
      openThread(threadId);
    }
  } catch (error) {
    taken.back();
    toast(`The thread did not start. ${error.message}`);
  }
}

/* ---------- One thread ---------- */

const title = (id) => shell.threads.get(id)?.title || main?.open.thread?.title || "New thread";

function thead() {
  const thread = shell.threads.get(S.open) ?? main?.open.thread;
  const project = thread?.projectId;
  const btw = shell.sideOf(S.open)
    ? `<button class="sq" data-do="pull" aria-label="Open btw chat">${icon("messages-square", 20)}</button>`
    : "";
  band($("thead"), project);
  fill(
    $("thead"),
    `<div><button class="sq" data-do="back" aria-label="Back to the list" style="color:#fff">${icon("chevron-left", 24)}</button><span class="title grow"><b class="cut">${esc(title(S.open))}</b><small>${badge(project, 12)}<span class="cut">${esc(nameOf(project))}</span>${signal()}</small></span>${btw}<button class="sq" data-do="ideas" aria-label="Ideas">${icon("lightbulb", 20)}</button></div>`,
  );
}

function show(id) {
  main?.close();
  if (!id) limitsSeen = undefined;
  S.open = id;
  watched = undefined;
  if (id) {
    S.last = id;
    main = new Talk(id, $("talk"), dock);
    fill($("dock"), "");
    box("mainbox", "Ask anything");
    thead();
  } else main = undefined;
  $("thread").classList.toggle("on", !!id);
  $("thread").inert = !id;
  $("home").inert = !!id;
  keep();
  home();
}

function openThread(id) {
  history.pushState({ thread: id }, "");
  show(id);
}

addEventListener("popstate", ({ state: place, hasUAVisualTransition }) => {
  document.activeElement?.blur();
  if (hasUAVisualTransition) {
    document.body.classList.add("still");
    setTimeout(() => document.body.classList.remove("still"), 100);
  }
  closeSheet();
  if (isPulled) pullTo(false);
  show(place?.thread);
});

const back = () => history.back();

/** Something about the threads, the projects or the accounts is new. */
let waiting;
function changed() {
  waiting ??= setTimeout(() => {
    waiting = undefined;
    if (!S.open) home();
    if (S.open) {
      thead();
      main?.changed();
    }
    if (isPulled) side?.changed();
    if (["projects", "usage"].includes(kind)) sheet(kind, true);
    if (kind === "ideas") drawIdeas();
  }, 60);
}

/* ---------- Reading ---------- */

/** A reply counts as read after the thread was on the screen for ten seconds, as in the window. */
const READ_AFTER = 10_000;
let watched;
function read() {
  const thread = shell.threads.get(S.open);
  const covered = document.hidden || kind || isPulled || !main?.open.loaded;
  const waits = !thread || !model.isUnread(thread) || model.status(thread) === "checking" || !!S.drafts[S.open];
  if (covered || waits) return void (watched = undefined);
  const done = thread.latestRunCompletedAt;
  if (watched?.done !== done) watched = { done, since: Date.now() };
  if (Date.now() - watched.since < READ_AFTER) return;
  watched = undefined;
  const visitedAt = new Date(Math.max(Date.now(), at(done))).toISOString();
  shell.threads.set(thread.id, { ...thread, lastVisitedAt: visitedAt });
  tell("The thread was not marked as read", { type: "thread.visit", threadId: thread.id, visitedAt, opened: true });
}

/** Times go on without drawing anything else again. */
function tick() {
  const now = Date.now();
  const say = (name, words) => {
    for (const element of document.querySelectorAll(`[data-${name}]`)) {
      const text = words(Number(element.dataset[name]), element);
      if (element.textContent !== text) element.textContent = text;
    }
  };
  say("from", (from) => model.running(from, now));
  say("ago", (time) => model.ago(time, now));
  say("long", (from) => {
    const seconds = Math.max(0, Math.floor((now - from) / 1000));
    return seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)}m ${seconds % 60}s`;
  });
  say("left", (time) => model.timeLeft(time - now));
  say("reset", (time) => time > now ? model.timeLeft(time - now) : "");
  say("word", (_, element) => `${model.word(element.dataset.word, Math.floor((now - Number(element.dataset.since)) / 1000))}…`);
}

/* ---------- Sheets ---------- */

const GRIP = '<button class="grip" aria-label="Close"><span class="bar"></span></button>';
const top_ = (name, buttons = "") =>
  `${GRIP}<header><h2 class="cut">${esc(name)}</h2>${buttons}<button class="sq" data-do="close" aria-label="Close">${icon("x", 20)}</button></header>`;

let desktop, askingDesktop = false;
async function readDesktop(start = false) {
  if (askingDesktop || kind !== "desktopUpdate") return;
  askingDesktop = true;
  if (start) {
    desktop = { ...desktop, busy: true, message: "Requesting update…" };
    sheet(kind, true);
  }
  try {
    desktop = await net.ask("slop.update", { start });
  } catch (error) {
    desktop = { message: net.connected ? error.message : "Waiting for your laptop to reconnect…" };
  } finally {
    askingDesktop = false;
    if (kind === "desktopUpdate") sheet(kind, true);
  }
}

const SHEETS = {
  desktopUpdate() {
    const version = desktop?.version ? `Version ${esc(desktop.version)}` : "";
    const target = desktop?.target ? `Update to ${esc(desktop.target)}` : "Check and install";
    const action = desktop?.available && !desktop.busy
      ? `<button class="pick" data-do="installDesktop">${icon("refresh-cw", 20)}${target}</button>`
      : "";
    const status = desktop?.message || (desktop?.available === false ? "Desktop updates are unavailable." : "");
    return `${top_("Update desktop")}<div class="body"><p class="note" role="status">${version} ${esc(desktop ? status : "Connecting…")}</p><p class="note">If an update is available, the app will restart when active threads finish. This closes terminals and their running commands. Your phone will reconnect automatically.</p>${action}</div>`;
  },
  projects() {
    const list = ["all", laptop, ...shell.recentProjects().map((one) => one.id)].filter(Boolean);
    const rows = [...new Set(list)].map((id) => {
      const wait = shell.inGroup("input", id === "all" ? undefined : id).length;
      const count = wait ? `<span class="badge" aria-label="${wait} need you">${wait}</span>` : "";
      return `<button class="pick${S.project === id ? " on" : ""}" data-project="${esc(id)}">${badge(id, 20)}<span class="grow cut">${esc(id === "all" ? "All projects" : nameOf(id))}</span>${count}</button>`;
    });
    return `${top_("Projects")}<div class="body">${rows.join("")}<p class="note">The number shows how many threads need you.</p><button class="pick" data-do="desktopUpdate">${icon("refresh-cw", 20)}Update desktop</button></div>`;
  },
  usage() {
    let newest = 0;
    const cards = accounts().map((one) => {
      const [name, rest] = titleOf(one.instanceId);
      const limits = model.readings(one.usageLimits, Date.now());
      if (limits.length) newest = Math.max(newest, at(one.usageLimits?.checkedAt) ?? 0);
      const bars = limits.map(({ name: what, used, left }) => {
        const color = used >= 100 ? "var(--err)" : used >= 80 ? "var(--warn)" : "var(--blue)";
        return `<div class="lim"><div><span class="cut">${esc(what)}</span><strong>${used}%</strong>used</div><div class="track"><i style="width:${used}%;background:${color}"></i></div>${left ? `Resets in ${left}` : "&nbsp;"}</div>`;
      });
      const body = bars.length ? `<div class="two">${bars.join("")}</div>` : `<p>${esc(model.noLimits(one.usageLimits))}</p>`;
      return `<div class="acct"><h3>${logo(one.instanceId)}<span class="cut">${esc(name)}</span><span class="muted cut">${esc(rest)}</span></h3>${body}</div>`;
    });
    const ago = newest ? model.ago(newest, Date.now()) : "";
    const checked = ago ? `<p class="note">Checked ${ago === "now" ? "just now" : `${ago} ago`}.</p>` : "";
    const again = `<button class="sq" data-do="refresh" aria-label="Refresh limits">${icon("refresh-cw", 18)}</button>`;
    return `${top_("AI usage", again)}<div class="body">${cards.join("") || '<p class="note">No account is switched on.</p>'}${checked}</div>`;
  },
  model() {
    const choice = chosen(modelKey(forBox));
    const own = choice?.instanceId;
    const people = accounts().map((one) => {
      const id = one.instanceId;
      const [name, rest] = titleOf(id);
      const first = model.readings(one.usageLimits, Date.now())[0];
      return `<button class="pick${id === own ? " on" : ""}" data-account="${esc(id)}">${logo(id, 18)}<span class="grow"><span class="cut" style="display:block">${esc(name)}</span>${rest ? `<small class="cut">${esc(rest)}</small>` : ""}</span>${first ? `${ring(first.used)}<span class="muted" style="font-size:13px">${first.used}%</span>` : ""}</button>`;
    });
    const list = modelsOf(own).filter((one) => !one.isLegacy || one.slug === choice.model);
    if (choice && !list.some((one) => one.slug === choice.model)) list.unshift({ slug: choice.model, name: modelWords(choice)[0] });
    const models = list.map(
      (one) =>
        `<button class="pick${one.slug === choice.model ? " on" : ""}" data-slug="${esc(one.slug)}"><span class="grow cut">${esc(one.name ?? one.slug)}</span><span class="tick">${one.slug === choice.model ? icon("check", 18) : ""}</span></button>`,
    );
    const option = choice && effortOf(choice);
    const value = option && effortValue(choice, option);
    const efforts = (option?.options ?? []).map(
      (one) => `<button data-effort="${esc(one.id)}" aria-pressed="${one.id === value}">${esc(one.label)}</button>`,
    );
    const effort = efforts.length ? `<h4>${esc(option.label ?? "Effort")}</h4><div class="seg">${efforts.join("")}</div>` : "";
    return `${top_("Account and model")}<div class="body"><h4>Account</h4>${people.join("")}<h4>Model</h4>${models.join("")}${effort}</div>`;
  },
  new() {
    return `${top_("New thread")}<div class="body"><button class="wherechip" data-do="where">${badge(fresh.project, 18)}<span class="grow cut">${esc(nameOf(fresh.project))}</span>${icon("chevron-down", 16)}</button><div class="box" id="newbox"></div></div>`;
  },
  where() {
    const list = [laptop, ...shell.recentProjects().map((one) => one.id)].filter(Boolean);
    const rows = [...new Set(list)].map(
      (id) =>
        `<button class="pick${fresh.project === id ? " on" : ""}" data-where="${esc(id)}">${badge(id, 20)}<span class="grow cut">${esc(nameOf(id))}</span></button>`,
    );
    return `${top_("Where should it work?")}<div class="body">${rows.join("")}</div>`;
  },
  ideas() {
    const list = [ideaFor, laptop, ...shell.recentProjects().map((one) => one.id)].filter(Boolean);
    const options = [...new Set(list)].map((id) => `<option value="${esc(id)}">${esc(nameOf(id))}</option>`);
    const bigger = `<button class="sq" data-do="wide" aria-label="Full screen" aria-pressed="${wide}">${icon("maximize-2", 18)}</button>`;
    return `${top_("Ideas", bigger)}<div class="body"><div class="box" id="ideabox"><textarea rows="1" aria-label="Idea" placeholder="Write down an idea"></textarea><div class="tools"><select aria-label="Project">${options.join("")}</select><span class="grow"></span><button class="send" data-do="keepIdea" aria-label="Save"><i>${icon("arrow-up", 19)}</i></button></div></div><div id="ideas"></div></div>`;
  },
  menu() {
    const thread = shell.threads.get(S.open) ?? {};
    const archived = model.isArchived(thread);
    const row = (does, name, words) => `<button class="pick" data-do="${does}"><span class="muted">${icon(name, 20)}</span>${words}</button>`;
    const rows = [row("shelve", archived ? "archive-restore" : "archive", archived ? "Take out of Archive" : "Move to Archive")];
    if (model.canBeUnread(thread)) rows.push(row("unread", "message-circle-question-mark", "Mark as unread"));
    return `${top_(title(S.open))}<div class="body">${rows.join("")}</div>`;
  },
};

/** Opens a sheet, or draws the open one again. */
function sheet(name, again) {
  const element = $("sheet");
  const previous = kind;
  const down = again || kind === name ? (element.querySelector(".body")?.scrollTop ?? 0) : 0;
  kind = name;
  const html = SHEETS[name]();
  if (again && element.told === html) return;
  const resize = previous && (!again || name === "model") && !reducedMotion.matches;
  const height = resize && element.querySelector(".body").offsetHeight;
  element.told = html;
  element.innerHTML = html;
  element.setAttribute("aria-label", name);
  const body = element.querySelector(".body");
  if (name === "new") box("newbox", "What should the agent do?");
  if (name === "ideas") ideaBox();
  element.classList.toggle("full", name === "ideas" && wide);
  if (resize) {
    const next = body.offsetHeight;
    if (height !== next)
      body.animate({ height: [`${height}px`, `${next}px`] }, { duration: 200, easing: colors.easing });
    if (previous !== name) appear(body);
  }
  body.scrollTop = down;
  drag(element, closeAll);
  if (again) return;
  $("scrim").classList.add("on");
  element.inert = false;
  requestAnimationFrame(() => {
    element.style.transform = "";
    element.classList.add("on");
    const text = ($("newbox") ?? $("ideabox"))?.querySelector("textarea");
    if (text) size(text);
  });
}

function closeSheet() {
  kind = null;
  document.activeElement?.blur();
  $("sheet").classList.remove("on");
  $("sheet").inert = true;
  $("sheet").style.transform = "";
  if (!isPulled) $("scrim").classList.remove("on");
}

/** The sheets of a new thread go back to it. */
function closeAll() {
  if (kind === "where" || (kind === "model" && forBox === "newbox")) return sheet("new");
  closeSheet();
}

function choose(choice, selector) {
  S.models[modelKey(forBox)] = choice;
  keep();
  refresh(forBox);
  sheet("model", true);
  highlight($("sheet").querySelector(selector));
}

/* ---------- Ideas ---------- */

/** What the owner wants to remember, by project: the same list as in the window. */
let ideas, ideaFor, savesIdea;
let wide = false;
const OTHER = "Other";

async function askIdeas(body) {
  const answer = await fetch("/api/ideas", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(10_000),
  });
  if (!answer.ok) throw new Error("Your laptop could not do that.");
  ideas = (await answer.json()).ideas;
  drawIdeas();
}
/** The same for a list that is on the screen already. */
const tellIdeas = (body, problem) => void askIdeas(body).catch(() => toast(problem));

function ideaBox() {
  const text = $("ideabox").querySelector("textarea");
  text.value = S.idea ?? "";
  const idle = () => $("ideabox").querySelector(".send").classList.toggle("idle", !text.value.trim());
  text.oninput = () => {
    S.idea = text.value;
    keep();
    size(text);
    idle();
  };
  const place = $("ideabox").querySelector("select");
  place.value = ideaFor ?? "";
  place.onchange = () => {
    ideaFor = place.value;
    drawIdeas();
  };
  idle();
  drawIdeas();
}

function drawIdeas() {
  const element = $("ideas");
  if (kind !== "ideas" || !element) return;
  if (!ideas) return patch(element, [["none", '<p class="note">Loading…</p>']]);
  const groups = new Map();
  // The newest first, and what is done below the rest.
  const list = ideas.map((idea, place) => ({ ...idea, place })).reverse();
  for (const idea of [...list.filter((one) => !one.done), ...list.filter((one) => one.done && wide)]) {
    const name = idea.project ?? OTHER;
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name).push(idea);
  }
  const front = nameOf(ideaFor);
  const order = (name) => (name === front ? 0 : name === OTHER ? 2 : 1);
  const rows = [];
  for (const [name, mine] of [...groups].sort(([a], [b]) => order(a) - order(b))) {
    const id = name === "Home" ? laptop : shell.projects.find((one) => one.title === name)?.id;
    rows.push([`head ${name}`, `<h4 class="idea-head">${id ? badge(id, 16) : icon("lightbulb", 16)}<span class="cut">${esc(name)}</span></h4>`]);
    for (const { source, text, done, written, place } of mine) {
      const time = wide && written ? `<small>${esc(written.split(", in ")[0])}</small>` : "";
      rows.push([
        source,
        `<div class="idea${done ? " done" : ""}"><button class="sq" role="checkbox" aria-checked="${done}" data-finish="${place}" aria-label="Done"><i>${done ? icon("check", 14) : ""}</i></button><p>${esc(text)}${time}</p><button class="sq" data-forget="${place}" aria-label="Delete idea">${icon("trash-2", 16)}</button></div>`,
      ]);
    }
  }
  if (!rows.length) rows.push(["none", `<p class="note">${ideas.length ? "No open ideas. The full screen has the done ones." : "No ideas yet."}</p>`]);
  patch(element, rows);
}

async function keepIdea() {
  const text = (S.idea ?? "").trim();
  if (!text || savesIdea) return;
  savesIdea = true;
  try {
    await askIdeas({ op: "idea.add", text, where: nameOf(ideaFor) });
    // What was typed meanwhile is another idea.
    if ((S.idea ?? "").trim() !== text) return;
    delete S.idea;
    keep();
    if (!$("ideabox")) return;
    const field = $("ideabox").querySelector("textarea");
    field.value = "";
    field.oninput();
  } catch {
    toast("The idea was not saved. Your text is still here, so try again.");
  } finally {
    savesIdea = false;
  }
}

/* ---------- The btw chat ---------- */

let isPulled = false;

function prepareSide() {
  sideId = shell.sideOf(S.open)?.id;
  drawSide();
}

function drawSide() {
  $("btw").innerHTML =
    `${GRIP}<header><h2>Btw</h2><button class="add" data-do="add">Add to chat</button><button class="sq" data-do="anew" aria-label="New btw chat">${icon("square-pen", 18)}</button><button class="sq" data-do="unpull" aria-label="Close btw chat">${icon("x", 20)}</button></header><div class="from"><span>${icon("messages-square", 14)}</span><span class="cut">Context from ${esc(title(S.open))}</span></div><div class="talk" id="sidetalk"></div><div id="sidefoot"><div class="box" id="sidebox"></div></div>`;
  side?.close();
  side = new Talk(sideId, $("sidetalk"), sidePainted);
  box("sidebox", "Ask something on the side");
  drag($("btw"), () => pullTo(false));
}

function focusSide() {
  $("sidebox").querySelector("textarea").focus({ preventScroll: true });
}

function sidePainted() {
  const none = !sideId;
  document.querySelector("[data-do=add]").disabled = none;
  document.querySelector("[data-do=anew]").style.display = none ? "none" : "";
  refresh("sidebox");
}

/** Sends a question to the btw chat. The first one makes the chat, a copy of the thread. */
async function ask() {
  const parent = S.open;
  const talk = side;
  const problem = photoProblem(draftPhotos.get(`side:${parent}`) ?? []);
  if (problem) return toast(problem);
  const choice = chosen(modelKey("sidebox"));
  const taken = take("sidebox");
  if (!taken.text && !taken.attachments.length) return;
  try {
    if (!talk.id) {
      const id = uuid();
      const early = { id: "early", text: taken.text };
      talk.pending.push(early);
      talk.changed();
      await net
        .ask("orchestration.dispatchCommand", {
          type: "thread.fork",
          commandId: uuid(),
          createdBy: "user",
          creationSource: "web",
          sourceThreadId: parent,
          targetThreadId: id,
          sourcePoint: { type: "latest_stable" },
          title: "Side chat",
          sideChat: true,
        })
        .finally(() => (talk.pending = talk.pending.filter((one) => one !== early)));
      talk.id = id;
      if (side === talk && S.open === parent) sideId = id;
      delete S.models[`side:${parent}`];
      if (!talk.closed) talk.follow();
    }
    await dispatch(talk, talk.id, taken.text, choice, taken);
    taken.done();
  } catch (error) {
    talk.changed();
    taken.back();
    toast(`The btw chat got nothing. ${error.message}`);
  }
}

function pullTo(up) {
  const element = $("btw");
  if (up && !isPulled) prepareSide();
  isPulled = up;
  element.classList.remove("drag");
  element.style.transform = "";
  element.classList.toggle("on", up);
  element.inert = !up;
  $("scrim").classList.toggle("on", up || !!kind);
  if (up) return;
  document.activeElement?.blur();
  side?.close();
  side = undefined;
}

/** Follows a finger on a handle. `end` gets how far it went and how fast it was. */
function moves(handle, { begin, move, end }) {
  let from = null;
  let [far, last, speed, time] = [0, 0, 0, 0];
  handle.onpointerdown = (event) => {
    const button = event.target.closest("button");
    if (button && button !== handle && !button.matches(".grip")) return;
    [from, last, far, speed, time] = [event.clientY, event.clientY, 0, 0, event.timeStamp];
    handle.setPointerCapture(event.pointerId);
  };
  handle.onpointermove = (event) => {
    if (from === null) return;
    const now = event.clientY - from;
    if (!far && Math.abs(now) < 6) return;
    if (!far) begin();
    far = now || 0.1;
    speed = (event.clientY - last) / Math.max(1, event.timeStamp - time);
    [last, time] = [event.clientY, event.timeStamp];
    move(now);
  };
  handle.onpointerup = handle.onpointercancel = () => {
    if (from === null) return;
    from = null;
    if (!far) return;
    end(far, speed);
    handle.dataset.dragged = 1;
    setTimeout(() => delete handle.dataset.dragged, 60);
  };
}

function drag(element, shut) {
  for (const handle of [element.querySelector(".grip"), element.querySelector("header")])
    moves(handle, {
      begin: () => element.classList.add("drag"),
      move: (far) => (element.style.transform = `translateY(${Math.max(0, far)}px)`),
      end(far, speed) {
        element.classList.remove("drag");
        if (far > 120 || speed > 0.5) shut();
        else element.style.transform = "";
      },
    });
  const grip = element.querySelector(".grip");
  grip.onclick = () => grip.dataset.dragged || shut();
}

/* ---------- What the buttons do ---------- */

function limits(id, again) {
  net.ask("server.refreshProviders", { limitsOnly: true, fresh: again, ...(id ? { instanceId: id } : {}) }).then(
    () => again && toast("Limits are up to date"),
    (error) => again && toast(`The limits could not be read. ${error.message}`),
  );
}

const oldLimits = (one) => Date.now() - (at(one?.usageLimits?.checkedAt) ?? Date.now()) > LIMITS_OLD;
let limitsSeen;
function keepLimits(id) {
  if (!id || !net.connected || document.hidden || id === limitsSeen) return;
  const one = provider(id);
  if (!one?.usageLimits) return;
  limitsSeen = id;
  if (oldLimits(one)) limits(id, false);
}

const DO = {
  projects: () => sheet("projects"),
  desktopUpdate() {
    desktop = undefined;
    sheet("desktopUpdate");
    void readDesktop();
  },
  installDesktop: () => readDesktop(true),
  usage() {
    sheet("usage");
    if (accounts().some(oldLimits)) limits(undefined, false);
  },
  refresh: () => limits(undefined, true),
  new() {
    fresh = { project: S.project === "all" ? (fresh.project ?? laptop) : S.project };
    if (!fresh.project) return toast("Still loading. Try again in a moment.");
    sheet("new");
  },
  ideas() {
    // In a thread, an idea is for the project of the thread.
    const here = S.open ? (shell.threads.get(S.open) ?? main?.open.thread)?.projectId : S.project === "all" ? undefined : S.project;
    ideaFor = here ?? ideaFor ?? laptop;
    if (!ideaFor) return toast("Still loading. Try again in a moment.");
    wide = false;
    sheet("ideas");
    askIdeas({ op: "ideas" }).catch(() => {
      if (kind === "ideas" && !ideas) fill($("ideas"), '<p class="note">Your ideas could not be read. Close this and open it again.</p>');
    });
  },
  wide() {
    wide = !wide;
    $("sheet").classList.toggle("full", wide);
    $("sheet").querySelector('[data-do="wide"]').setAttribute("aria-pressed", wide);
    drawIdeas();
  },
  keepIdea,
  where: () => sheet("where"),
  back,
  menu: () => sheet("menu"),
  close: closeAll,
  pull: () => pullTo(true),
  unpull: () => pullTo(false),
  undo() {
    undo?.();
    $("toast").classList.remove("on");
  },
  more() {
    more += 100;
    home();
  },
  add() {
    S.chips[S.open] = { id: sideId, label: "Btw chat" };
    pullTo(false);
    redraw("mainbox");
  },
  anew() {
    sideId = undefined;
    drawSide();
    focusSide();
  },
  unchip() {
    delete S.chips[S.open];
    redraw("mainbox");
  },
  dismiss() {
    const request = main.open.request();
    tell("The question was not dismissed", { type: "thread.user-input.dismiss", threadId: S.open, requestId: request.id });
  },
  answered() {
    const request = main.open.request();
    const mine = answers.get(request?.id);
    if (mine) answer(request, mine);
  },
  goon: () => goOn(),
  switch() {
    const spare = spareFor(chosen(S.open), 100);
    if (spare) goOn(spare);
  },
  resume() {
    const limit = main.open.limit();
    const known = shell.threads.get(S.open)?.limitRecovery;
    const autoResume = !(known?.autoResume && known.runId === limit.runId);
    const limitRecovery = { runId: limit.runId, resetAt: limit.failure?.resetAt, autoResume };
    tell("That could not be changed", { type: "thread.metadata.update", threadId: S.open, limitRecovery });
  },
  shelve() {
    const thread = shell.threads.get(S.open);
    if (!thread) return;
    const [threadId, archived] = [thread.id, model.isArchived(thread)];
    const failed = "The thread could not be moved";
    if (!archived && model.group(thread) === "working") return toast("This thread is still working. Stop it first.");
    closeSheet();
    back();
    const restore = () => tell(failed, { type: "thread.unsettle", threadId, reason: "user" });
    if (archived) return restore();
    const settle = () => tell(failed, { type: "thread.settle", threadId });
    toast("Moved to Archive", restore);
    // The server moves no thread that waits for an answer, so the question ends first.
    if (!["approval", "input", "action"].includes(model.status(thread))) return settle();
    command("The thread could not be stopped", { type: "thread.stop", threadId })
      .then(() => settleOnceStopped(threadId, settle, Date.now() + 10_000))
      .catch(() => {});
  },
  unread() {
    const threadId = S.open;
    closeSheet();
    back();
    const { settledAt, latestRunCompletedAt } = shell.threads.get(threadId) ?? {};
    if (settledAt) tell("The thread could not be moved", { type: "thread.unsettle", threadId, reason: "user" });
    if (latestRunCompletedAt) tell("The thread was not marked as unread", { type: "thread.mark-unread", threadId });
  },
};

function settleOnceStopped(id, settle, limit) {
  const thread = shell.threads.get(id);
  if (!thread) return;
  if (!["approval", "input", "action", "working", "preparing"].includes(model.status(thread))) return settle();
  if (Date.now() > limit) return toast("The thread did not stop, so it was not moved to Archive.");
  setTimeout(() => settleOnceStopped(id, settle, limit), 250);
}

const TAPS = {
  slash(name, button) {
    const box = button.closest(".box");
    const text = box.querySelector("textarea");
    if (!/^\/[\w-]*$/.test(text.value)) return;
    text.value = `/${name} `;
    text.oninput();
    if (name === "model" || (name === "fork" && box.id === "mainbox")) void send(box.id);
    else text.focus();
  },
  do: (what) => DO[what](),
  finish(place) {
    const { source, done } = ideas[place];
    tellIdeas({ op: "idea.done", source, done: !done }, "The idea was not changed. Try again.");
    // The small list has only the open ones, so it is gone from there.
    const next = `- [x]${source.slice(5)}`;
    if (!done && !wide) toast("Marked as done", () => tellIdeas({ op: "idea.done", source: next, done: false }, "The idea was not changed."));
  },
  forget(place) {
    const { source, text, project } = ideas[place];
    tellIdeas({ op: "idea.delete", source }, "The idea was not deleted. Try again.");
    toast("Idea deleted", () => tellIdeas({ op: "idea.add", text, where: project ?? "" }, "The idea was not brought back."));
  },
  photos: (place) => $(place).querySelector('input[type="file"]').click(),
  retryPhoto(id, button) {
    const { key } = boxes[button.closest(".box").id]();
    const photo = draftPhotos.get(key)?.find((one) => one.key === id);
    if (photo?.state === "failed") void uploadPhoto(key, photo);
  },
  removePhoto(id, button) {
    const { key } = boxes[button.closest(".box").id]();
    const photos = draftPhotos.get(key) ?? [];
    const photo = photos.find((one) => one.key === id);
    if (!photo) return;
    const rest = photos.filter((one) => one !== photo);
    if (rest.length) draftPhotos.set(key, rest);
    else draftPhotos.delete(key);
    URL.revokeObjectURL(photo.url);
    deleteUpload(photo.attachment?.id);
    photosChanged(key);
  },
  tab(name) {
    if (S.tab === name) return void $("list").scrollTo({ top: 0, behavior: reducedMotion.matches ? "auto" : "smooth" });
    S.tab = name;
    more = 0;
    home();
    appear($("group"));
    $("list").scrollTop = 0;
  },
  open: openThread,
  fold(key, button) {
    const talk = button.closest("#sidetalk") ? side : main;
    if (!talk.opened.delete(key)) talk.opened.add(key);
    talk.stick = false;
    moveRows(talk.element, () => talk.paint(true));
  },
  now: (runId) => tell("The agent did not stop to read it", { type: "run.read-now", threadId: S.open, runId }),
  answer: (place) => pick(Number(place)),
  decide(decision) {
    const request = main.open.request();
    if (request) tell("The answer did not reach the agent", { ...respond(request), decision });
  },
  start(run) {
    const live = main.open.liveRun();
    const to = { threadId: S.open };
    if (live) tell("The message still waits", { type: "queued-message.promote-to-steer", ...to, queuedRunId: run, targetRunId: live.id });
    else tell("The message still waits", { type: "queued-run.start", ...to, runId: run });
  },
  cancel(run) {
    const text = main.open.messages.get(main.open.runs.get(run)?.userMessageId);
    command("The message still waits", { type: "queued-run.cancel", threadId: S.open, runId: run })
      .then(() => {
        // Its words come back into the box, so that nothing is lost.
        if (!text) return;
        S.drafts[S.open] = [S.drafts[S.open], text].filter(Boolean).join("\n\n");
        redraw("mainbox");
      })
      .catch(() => {});
  },
  send,
  model(place) {
    forBox = place;
    sheet("model");
  },
  project(id) {
    S.project = id;
    more = 0;
    keep();
    closeSheet();
    home();
    appear($("group"));
    $("list").scrollTop = 0;
  },
  where(project) {
    fresh = { project };
    sheet("new");
  },
  account(id) {
    const now = chosen(modelKey(forBox));
    const same = provider(now?.instanceId)?.driver === provider(id)?.driver;
    const has = same && modelsOf(id).some((one) => one.slug === now.model);
    choose(has ? { ...now, instanceId: id } : usualModel(id), "[data-account].on");
  },
  slug(slug) {
    const now = chosen(modelKey(forBox));
    // The same amount of thinking stays where the new model knows it.
    choose({ ...withoutSize(now), model: slug }, "[data-slug].on");
  },
  effort(value) {
    const now = chosen(modelKey(forBox));
    const { id } = effortOf(now);
    const others = (Array.isArray(now.options) ? now.options : []).filter((one) => one.id !== id);
    choose({ ...now, options: [...others, { id, value }] }, '[data-effort][aria-pressed="true"]');
  },
};

$("app").addEventListener("click", (event) => {
  const button = event.target.closest("button");
  if (!button || button.disabled) return;
  for (const [name, value] of Object.entries(button.dataset)) if (TAPS[name]) return void TAPS[name](value, button);
});
$("scrim").onclick = () => (kind ? closeAll() : pullTo(false));
addEventListener("keydown", (event) => {
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
    const place = event.target.closest?.(".box")?.id;
    if (place === "ideabox") keepIdea();
    else if (place) send(place);
  } else if (event.key === "Escape") {
    if (kind) closeAll();
    else if (isPulled) pullTo(false);
    else if (S.open) back();
  }
});
/** An address that ran out is asked for again. */
document.addEventListener(
  "error",
  ({ target }) => {
    if (target.tagName !== "IMG") return;
    for (const [key, address] of pictures) if (address && target.getAttribute("src") === address) pictures.set(key, "");
    changed();
  },
  true,
);

/* ---------- The size of the screen ---------- */

const view = window.visualViewport;
function fit() {
  if (!view || view.scale > 1.01) return;
  const typing = innerHeight - view.height > 120;
  $("app").style.height = typing ? `${view.height}px` : "";
  $("app").style.transform = typing && view.offsetTop ? `translateY(${view.offsetTop}px)` : "";
  document.documentElement.classList.toggle("typing", typing);
  for (const talk of [main, side]) if (talk?.stick) talk.element.scrollTop = talk.element.scrollHeight;
}
view?.addEventListener("resize", fit);
view?.addEventListener("scroll", fit);

/* ---------- The connection ---------- */

let lostAt;
/** Shows a new strength of the connection. A short break is only weak, as it says nothing below either. */
function judge() {
  const breaks = !net.connected && (lostAt === undefined || Date.now() - lostAt < 1500);
  const now = breaks ? "weak" : net.strength();
  if (now === strength) return;
  strength = now;
  changed();
}

const net = new Net({
  up() {
    lostAt = undefined;
    void readDesktop();
    $("offline").classList.remove("on");
    net.follow("orchestration.subscribeShell", {}, (item) => {
      shell.apply(item);
      changed();
    });
    net.follow("subscribeServerConfig", {}, (item) => {
      configure(item);
      changed();
    });
    net.ask("projects.ensureScratch", {}).then(({ projectId }) => {
      laptop = projectId;
      changed();
    }, () => {});
    main?.follow();
    side?.follow();
  },
  down() {
    limitsSeen = undefined;
    lostAt ??= Date.now();
    setTimeout(offline, 1500);
  },
  out() {
    recentTalks.clear();
    door();
  },
});

function offline() {
  if (net.connected || lostAt === undefined) return;
  const long = Date.now() - lostAt > 8000;
  $("offline").textContent = long
    ? "No connection. Is your laptop awake, with Slop Factory open?"
    : "Connecting…";
  $("offline").classList.add("on");
}

function configure(item) {
  if (item.type === "snapshot" || item.type === "compactSnapshot") {
    config.settings = item.config.settings ?? {};
    config.providers = item.config.providers ?? config.providers;
    config.environment = item.config.environment?.environmentId ?? "";
  } else if (item.type === "settingsUpdated") config.settings = item.payload.settings;
  else if (["providerStatuses", "providersUpdated"].includes(item.type) && item.payload.providers)
    config.providers = item.payload.providers;
}

setInterval(() => {
  if (document.hidden) return;
  tick();
  if (net.connected && (desktop?.busy || desktop?.available === false)) void readDesktop();
  read();
  judge();
  if (lostAt !== undefined) offline();
}, 1000);
setInterval(() => !document.hidden && net.ping(), 5000);
const wake = () => {
  if (document.hidden) {
    limitsSeen = undefined;
    return;
  }
  if (!$("door").hidden) return;
  net.wake();
  if (S.open) keepLimits(chosen(S.open)?.instanceId);
};
document.addEventListener("visibilitychange", wake);
addEventListener("pageshow", (event) => event.persisted && wake());
addEventListener("online", wake);

/* ---------- Signing in ---------- */

function door(problem) {
  const element = $("door");
  element.hidden = false;
  element.innerHTML = `<img src="/phone/icon-180.png" alt=""><h1>Connect this phone</h1><p>In Slop Factory on your laptop, open Settings and press “Create link”. Type the 12 letters and numbers at the end of the link here.</p><input aria-label="Code" placeholder="Code" autocomplete="one-time-code" autocapitalize="characters" autocorrect="off" spellcheck="false" enterkeyhint="go"><button class="btn go">Connect</button><p class="bad" role="alert">${esc(problem ?? "")}</p>`;
}

async function signIn(code) {
  try {
    const answer = await fetch("/api/auth/browser-session", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ credential: code }),
    });
    if (answer.ok) return "";
    if (answer.status === 401) return "This code does not work. A code works once, for five minutes.";
    return "Your laptop could not sign this phone in. Try again.";
  } catch {
    return "No connection. Is your laptop awake, with Slop Factory open?";
  }
}

const codeIn = (text) => (/token=([^&\s]+)/.exec(text)?.[1] ?? text).trim();
$("door").onsubmit = async (event) => {
  event.preventDefault();
  const [input, button] = [$("door").querySelector("input"), $("door").querySelector(".btn")];
  const code = codeIn(input.value);
  if (!code) return input.focus();
  button.disabled = true;
  const problem = await signIn(code);
  button.disabled = false;
  $("door").querySelector(".bad").textContent = problem;
  if (problem) return;
  input.blur();
  $("door").hidden = true;
  net.start();
};

async function begin() {
  const place = history.state?.thread;
  const code = location.pathname === "/pair" ? codeIn(location.hash) : "";
  history.replaceState(null, "", "/");
  fill($("new-thread"), icon("square-pen", 22));
  fill($("thread-menu"), icon("ellipsis", 24));
  home();
  const problem = code ? await signIn(code) : "";
  const session = await fetch("/api/auth/session", { cache: "no-store" })
    .then((answer) => answer.json())
    .catch(() => undefined);
  if (session?.authenticated === false) return door(problem);
  if (place) openThread(place);
  net.start();
}
void begin();
