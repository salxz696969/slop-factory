// Slop Factory Mobile: Home, Thread, ChatGPT-style collapsible Btw side chat, Sheets & Gestures.
import { ICONS } from "./icons.js";
import { LOST, Net } from "./net.js";
import { esc, highlightMatch, markdown, plain, plainSnippet, speechChunks, splitReference } from "./words.js";
import * as model from "./model.js";
import { ReplyReveal, settled, visibleProse } from "./writing.js";
import { mascot } from "./mascot.js";
import { closeDialog, confirmDialog, isDialogOpen, promptDialog } from "./dialog.js";
import { attachSheetDrag, setupEdgeBack, setupRowGestures } from "./gestures.js";

const $ = (id) => document.getElementById(id);
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const { at } = model;

// Enable :active press feedback on iOS Safari.
document.addEventListener("touchstart", () => {}, { passive: true });

const uuid = () =>
  crypto.randomUUID?.() ??
  "10000000-1000-4000-8000-100000000000".replace(/[018]/g, (digit) =>
    (digit ^ (crypto.getRandomValues(new Uint8Array(1))[0] & (15 >> (digit / 4)))).toString(16),
  );

const icon = (name, size = 18) =>
  `<svg class="i" style="--s:${size}px" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name] ?? ICONS.zap}</svg>`;

/** The Slop Factory picture, the same one the phone keeps on its home screen. */
const appMark = (size) =>
  `<img class="app-mark" src="/phone/icon-192.png" width="${size}" height="${size}" alt="">`;

/** Your window is on: the phone from before the separate tiles and the mascot. */
const oldPhone = () => document.documentElement.classList.contains("old");

/** The picture of an empty list. The old phone uses a small icon; the current one uses the mascot. */
function emptyMark(scene, iconName) {
  if (oldPhone()) return `<span class="empty-ic">${icon(iconName, 26)}</span>`;
  return mascot(scene);
}

// The star of work, as rust-ui/src/spark.rs draws it: arms, their length and their thickness for each picture.
const STARS = [
  [0, 0, 0],
  [4, 0.62, 1.3],
  [8, 0.78, 1.1],
  [6, 0.9, 1.4],
  [6, 1, 1.8],
  [8, 1, 1.6],
];
function star(picture = 4) {
  const [arms, long, thick] = STARS[picture];
  const r = 6.5;
  const body = arms
    ? Array.from({ length: arms }, (_, arm) => {
        const angle = 2 * Math.PI * (arm / arms - 0.25);
        const [x, y] = [Math.cos(angle) * r * long, Math.sin(angle) * r * long].map((v) => v.toFixed(2));
        return `<path d="M0 0L${x} ${y}" stroke-width="${thick}"/>`;
      }).join("")
    : `<circle r="${(r * 0.24).toFixed(2)}" fill="currentColor" stroke="none"/>`;
  return `<svg class="star" viewBox="-8 -8 16 16" stroke="currentColor" stroke-linecap="round" aria-hidden="true">${body}</svg>`;
}
const STAR = star(4);
const STAR_PICTURES = STARS.map((_, picture) => star(picture));

const TABS = [...model.GROUPS, "ideas"];
const GROUPS = {
  ideas: ["Ideas", "lightbulb", "Ideas"],
  done: ["Recently done", "check", "Done", "All caught up", "Finished chats show up here.", "done"],
  input: ["Needs my input", "message-circle-question-mark", "Input", "Nothing needs you", "Approvals and questions land here.", "sleep"],
  working: ["Working", "loader", "Working", "Nothing running", "Start a chat with the button below.", "idea"],
  archive: ["Archive", "archive", "Archive", "Archive is empty", "Read chats move here after a while.", "folder"],
};

// The color of each kind of work (color_of in rust-ui/src/spark.rs). Red and amber are left to what failed or stopped.
const HUES = {
  terminal: "#c4a7f5",
  "square-pen": "#9ddb9f",
  eye: "#8fbdf5",
  search: "#7fd6d6",
  globe: "#f2a7d3",
  bot: "#c9dc8a",
  wrench: "#e6d595",
};
const HUE_OTHER = "#b4b9d6";
const END_COLORS = { failed: "#ff6b80", stopped: "#ffb900" };
/** How a call ended, as End::of in rust-ui/src/spark.rs. */
function endOf(item) {
  if (item.status === "failed") return "failed";
  if (["declined", "interrupted", "cancelled", "stopped"].includes(item.status)) return "stopped";
  return "done";
}
/** A line of work in pieces, the first word strong, and in a line for several calls each number too (spark::pieces). */
function pieces(line, counts, running = false) {
  const space = line.indexOf(" · ") >= 0 ? line.indexOf(" · ") : line.indexOf(" ") >= 0 ? line.indexOf(" ") : line.length;
  const head = esc(line.slice(0, space));
  const prefix = running ? `<b class="shimmer" data-text="${head}">${head}</b>` : `<b>${head}</b>`;
  let rest = line.slice(space);
  if (counts) rest = esc(rest).replace(/\d+/g, (number) => `<b>${number}</b>`);
  else rest = esc(rest);
  return prefix + rest;
}
/** The star and word of a run: orange for Claude, blue for the others (spark::accent). */
const accentOf = (id) => (isClaude(id) ? "#d97757" : "#6bb0ff");

const ARCHIVE_PAGE = 60;
const LIMITS_OLD = 120_000;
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
  idea: "",
  speechRate: 1,
  alertsOff: false,
  mutedProjects: [],
  ...saved(),
};
S.tab = "input";
S.open = undefined;
let searchQuery = "";
let searchFocused = false;
let projectFilter = "";
/** The list of models: its tab ("fav" or "all"), the words looked for and whether the slots can be moved. */
let modelTab = "fav";
let modelQuery = "";
let ranking = false;
/** Which list is showing, so a change between Favorites and All models can move. */
let modelPage = "";
let modelFrom = "";

function keep() {
  const { project, drafts, chips, models, idea, speechRate, alertsOff, mutedProjects } = S;
  try {
    localStorage.setItem(KEPT, JSON.stringify({ project, drafts, chips, models, idea, speechRate, alertsOff, mutedProjects }));
  } catch {
    // Private browsing ignores storage errors.
  }
}

const shell = new model.Shell();
const config = { providers: [], settings: {}, environment: "" };
let laptop;
let barColors = {};
let main;
let side;
let kind = null;
let forBox;
let menuThreadId;
let fresh = { project: undefined };
let more = 0;
let approveAlways = false;
let doneIdeasOpen = false;
const answers = new Map();

/** Per-parent-thread Btw UI state: { sideId, mode: "none"|"open"|"collapsed", status, unseen, snippet, messageCount, dismissed } */
const btwMap = new Map();
function btwOf(parentId) {
  if (!parentId) return { sideId: undefined, mode: "none", status: "idle", unseen: false, snippet: "", messageCount: 0, dismissed: false };
  let st = btwMap.get(parentId);
  if (!st) {
    st = { sideId: undefined, mode: "none", status: "idle", unseen: false, snippet: "", messageCount: 0, dismissed: false };
    btwMap.set(parentId, st);
  }
  return st;
}

const isBtwOpen = () => !!S.open && btwOf(S.open).mode === "open";
const btwDraftKey = (parentId) => `side:${parentId}`;

function isBtwEmpty(parentId) {
  const st = btwOf(parentId);
  const draft = (S.drafts[btwDraftKey(parentId)] ?? "").trim();
  const photos = draftPhotos.get(btwDraftKey(parentId)) ?? [];
  return !st.sideId && !draft && photos.length === 0;
}

function hasThreadBtw(parentId) {
  if (!parentId) return false;
  const st = btwMap.get(parentId);
  if (st?.dismissed && !shell.sideOf(parentId)) return false;
  const serverSide = shell.sideOf(parentId);
  const draft = (S.drafts[btwDraftKey(parentId)] ?? "").trim();
  const photos = draftPhotos.get(btwDraftKey(parentId)) ?? [];
  return !!serverSide || !!st?.sideId || !!draft || photos.length > 0;
}

/* ---------- Small DOM & Clipboard Helpers ---------- */

function fill(element, html) {
  if (!element || element.told === html) return false;
  element.told = html;
  element.innerHTML = html;
  return true;
}

/** Updates `.ai` children at block granularity so unchanged paragraphs, code blocks, and media never flicker. */
function patchAiBlocks(target, nextNode, nextBlocks) {
  const prevBlocks = target._blocks ?? [];
  const nextChildren = [...nextNode.children];
  let diffAt = 0;
  while (diffAt < prevBlocks.length && diffAt < nextBlocks.length && prevBlocks[diffAt] === nextBlocks[diffAt]) {
    diffAt++;
  }
  while (target.children.length > diffAt) target.lastElementChild.remove();
  for (let i = diffAt; i < nextChildren.length; i++) target.append(nextChildren[i]);
  target._blocks = nextBlocks;
  return diffAt;
}

function patch(element, rows, animate = false) {
  const known = element.rows ?? new Map();
  const canMove = animate && !reducedMotion.matches && known.size > 0;
  const beforeTops = canMove ? new Map() : null;
  if (beforeTops) {
    for (const [key, { node }] of known) {
      if (node.isConnected) beforeTops.set(key, node.getBoundingClientRect().top);
    }
  }
  const next = new Map();
  const added = [];
  let place = element.firstElementChild;
  for (const [name, html] of rows) {
    let key = name;
    while (next.has(key)) key += "+";
    let one = known.get(key);
    if (!one || one.html !== html) {
      const template = document.createElement("template");
      template.innerHTML = html;
      const node = template.content.firstElementChild;
      if (
        one &&
        node.hasAttribute("data-fold") &&
        one.node.hasAttribute("data-fold") &&
        one.node.textContent === node.textContent &&
        one.node.ariaExpanded !== node.ariaExpanded
      ) {
        one.node.ariaExpanded = node.ariaExpanded;
        one.html = html;
      } else if (one && one.node.classList.contains("ai") && node.classList.contains("ai") && one.node.className === node.className) {
        const nextBlocks = [...node.children].map((child) => child.outerHTML);
        patchAiBlocks(one.node, node, nextBlocks);
        one.html = html;
        one.patched = true;
      } else {
        if (node.classList.contains("ai")) node._blocks = [...node.children].map((child) => child.outerHTML);
        if (one) {
          if (place === one.node) place = node;
          one.node.replaceWith(node);
        } else if (canMove) {
          added.push(node);
        }
        one = { html, node, patched: true };
      }
    } else {
      one.patched = false;
    }
    next.set(key, one);
    if (place === one.node) place = place.nextElementSibling;
    else element.insertBefore(one.node, place);
  }
  for (const [key, one] of known) if (!next.has(key)) one.node.remove();
  element.rows = next;
  if (beforeTops && added.length + beforeTops.size <= 80) {
    for (const [key, { node }] of next) {
      const oldTop = beforeTops.get(key);
      if (oldTop === undefined || !node.isConnected) continue;
      const dy = oldTop - node.getBoundingClientRect().top;
      if (Math.abs(dy) > 1 && Math.abs(dy) < 420) {
        node.animate([{ transform: `translateY(${dy}px)` }, { transform: "translateY(0)" }], {
          duration: 150,
          easing: "cubic-bezier(0, 0, 0.58, 1)",
        });
      }
    }
    for (const node of added) {
      if (node.isConnected && !node.classList.contains("ai")) {
        node.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: "cubic-bezier(0.4, 0, 0.2, 1)" });
      }
    }
  }
}

function execCopy(value) {
  const ta = document.createElement("textarea");
  ta.value = value;
  ta.setAttribute("readonly", "");
  ta.style.cssText = "position:fixed;left:-9999px;top:0;opacity:0";
  document.body.appendChild(ta);
  ta.select();
  ta.setSelectionRange(0, value.length);
  let ok = false;
  try {
    ok = document.execCommand("copy");
  } catch {
    ok = false;
  }
  ta.remove();
  return ok;
}

async function copyText(text) {
  const value = String(text ?? "");
  if (!window.isSecureContext || !navigator.clipboard?.writeText) {
    return execCopy(value);
  }
  try {
    await navigator.clipboard.writeText(value);
    return true;
  } catch {
    return execCopy(value);
  }
}

function flashCopied(button, origHtml) {
  if (button._copyTimer) clearTimeout(button._copyTimer);
  button.classList.add("ok");
  button.innerHTML = `${icon("check", 14)}<span>Copied</span>`;
  button._copyTimer = setTimeout(() => {
    button.classList.remove("ok");
    button.innerHTML = origHtml;
    button._copyTimer = undefined;
  }, 1600);
}

/* ---------- Read Aloud (Web Speech Synthesis) ---------- */

const hasSpeech = typeof window !== "undefined" && "speechSynthesis" in window && typeof SpeechSynthesisUtterance !== "undefined";
const SPEECH_RATES = [0.75, 1, 1.25, 1.5, 1.75, 2];
const speech = { key: "", chunks: [], index: 0, paused: false, gen: 0 };

function syncSpeechUi() {
  for (const btn of document.querySelectorAll("[data-read-msg]")) {
    const active = speech.key && btn.dataset.readMsg === speech.key;
    btn.classList.toggle("on", !!active);
    btn.setAttribute("aria-label", active ? "Stop reading aloud" : "Read aloud");
    btn.innerHTML = active
      ? '<span class="stop-sq"></span><span>Stop</span>'
      : `${icon("volume-2", 14)}<span>Read</span>`;
  }
  dock();
}

function stopSpeech() {
  speech.gen++;
  speech.key = "";
  speech.chunks = [];
  speech.index = 0;
  speech.paused = false;
  if (hasSpeech) {
    try {
      window.speechSynthesis.cancel();
    } catch {
      // Ignore browser speech errors.
    }
  }
  syncSpeechUi();
}

function speakFrom(index) {
  if (!hasSpeech || !speech.key) return;
  if (index < 0) index = 0;
  if (index >= speech.chunks.length) return stopSpeech();
  const gen = ++speech.gen;
  speech.index = index;
  speech.paused = false;
  try {
    window.speechSynthesis.cancel();
    const utter = new SpeechSynthesisUtterance(speech.chunks[index]);
    utter.rate = S.speechRate || 1;
    utter.onend = () => {
      if (speech.gen !== gen || speech.paused) return;
      if (speech.index + 1 < speech.chunks.length) speakFrom(speech.index + 1);
      else stopSpeech();
    };
    utter.onerror = (event) => {
      if (speech.gen !== gen) return;
      if (event?.error === "canceled" || event?.error === "interrupted") return;
      stopSpeech();
      toast("Could not read aloud.");
    };
    window.speechSynthesis.speak(utter);
  } catch {
    stopSpeech();
    toast("Could not start speech.");
    return;
  }
  syncSpeechUi();
}

function toggleSpeech(key, text) {
  if (!hasSpeech) return toast("Read aloud is not supported in this browser.");
  if (speech.key === key) return stopSpeech();
  const chunks = speechChunks(text);
  if (!chunks.length) return toast("Nothing to read aloud.");
  speech.key = key;
  speech.chunks = chunks;
  speakFrom(0);
}

function pauseOrResumeSpeech() {
  if (!speech.key) return;
  if (speech.paused) {
    speakFrom(speech.index);
  } else {
    speech.gen++;
    speech.paused = true;
    try {
      window.speechSynthesis.cancel();
    } catch {
      // Ignore browser speech errors.
    }
    syncSpeechUi();
  }
}

function stepSpeech(delta) {
  if (!speech.key) return;
  const next = Math.max(0, Math.min(speech.chunks.length - 1, speech.index + delta));
  if (speech.paused) {
    speech.index = next;
    syncSpeechUi();
  } else {
    speakFrom(next);
  }
}

function cycleSpeechRate() {
  const cur = S.speechRate || 1;
  const idx = SPEECH_RATES.indexOf(cur);
  S.speechRate = SPEECH_RATES[(idx + 1) % SPEECH_RATES.length];
  keep();
  if (speech.key && !speech.paused) speakFrom(speech.index);
  else syncSpeechUi();
}
addEventListener("pagehide", stopSpeech);

/* ---------- Phone notifications ---------- */

const hasPush = "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
const isIos = /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
let registration;
let pushKey;
let subscribed = false;
let changingAlerts = false;
let lastBadge;

if (hasPush) {
  navigator.serviceWorker.addEventListener("message", ({ data }) => {
    if (data?.type === "openUsage") {
      hideIdeas();
      closeLightbox();
      if (isBtwOpen()) collapseBtw();
      sheet("usage", true);
      return;
    }
    if (data?.type !== "openThread" || !data.threadId) return;
    hideIdeas();
    closeSheet();
    closeLightbox();
    if (isBtwOpen()) collapseBtw();
    if (S.open !== data.threadId) openThread(data.threadId);
  });
}

function notifyStatusText() {
  if (isIos && !homeScreen) return "Add to Home Screen";
  if (!hasPush) return "Not supported";
  if (Notification.permission === "denied") return "Blocked";
  if (changingAlerts) return "Updating…";
  if (!pushKey) return "Connect";
  if (!S.alertsOff && !subscribed) return "Allow";
  return subscribed && Notification.permission === "granted" ? "On" : "Off";
}

function drawAlerts() {
  const invite = $("alert-invite");
  invite.hidden = !pushKey || subscribed || S.alertsOff || Notification.permission === "denied";
  if (!invite.hidden) fill(invite.lastElementChild, icon("x", 16));
  updateBadge();
  if (kind === "projects") sheet(kind, true);
}

function saveSubscription(sub, mutedProjectIds = S.mutedProjects) {
  const subscription = sub ? { ...sub.toJSON(), mutedProjectIds } : null;
  return net.ask("slop.setPhoneAlerts", { subscription });
}

function subscribePhone() {
  return registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: pushKey });
}

async function prepareAlerts() {
  if (!hasPush || changingAlerts || (isIos && !homeScreen)) return;
  changingAlerts = true;
  try {
    if (!registration) {
      await navigator.serviceWorker.register("/sw.js");
      registration = await navigator.serviceWorker.ready;
    }
    const status = await net.ask("slop.phoneAlerts", {});
    const base64 = status.publicKey.replaceAll("-", "+").replaceAll("_", "/");
    pushKey = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
    let sub = await registration.pushManager.getSubscription();
    const key = sub?.options?.applicationServerKey;
    if (sub && (S.alertsOff || (key && String(new Uint8Array(key)) !== String(pushKey)))) {
      await sub.unsubscribe();
      sub = null;
    }
    // A browser may still require a tap even after permission was granted.
    if (!S.alertsOff && Notification.permission === "granted") {
      sub ??= await subscribePhone().catch(() => null);
    } else sub = null;
    if (status.enabled && !S.alertsOff && status.mutedProjectIds) {
      S.mutedProjects = status.mutedProjectIds;
      keep();
    }
    if (sub || status.enabled) await saveSubscription(sub);
    subscribed = !!sub;
  } catch {
    pushKey = undefined;
  } finally {
    changingAlerts = false;
    drawAlerts();
  }
}

async function toggleNotifications() {
  if (isIos && !homeScreen) return toast("In Safari, tap Share → Add to Home Screen. Open the new icon to enable alerts.");
  if (!hasPush) return toast("This browser does not support phone alerts.");
  if (Notification.permission === "denied") return toast("Allow notifications in your phone settings first.");
  if (changingAlerts) return toast("Connecting to your laptop…");
  if (!net.connected) return toast("Reconnect to your laptop first.");
  if (!pushKey) {
    await prepareAlerts();
    return toast(!pushKey ? "Could not connect to the notification service." :
      subscribed ? "Notifications are on" : "Ready. Tap Notifications again.");
  }
  changingAlerts = true;
  try {
    if (subscribed) {
      await saveSubscription(null);
      subscribed = false;
      S.alertsOff = true;
      keep();
      const sub = await registration.pushManager.getSubscription();
      await sub?.unsubscribe();
      for (const n of await registration.getNotifications?.() ?? []) n.close();
    } else {
      // Safari needs the subscription request directly inside the tap.
      const sub = await subscribePhone();
      try {
        await saveSubscription(sub);
      } catch (error) {
        await sub.unsubscribe();
        throw error;
      }
      subscribed = true;
      S.alertsOff = false;
      keep();
    }
    toast(subscribed ? "Notifications turned on" : "Notifications turned off");
  } catch (error) {
    toast(Notification.permission === "denied" ? "Notifications are blocked in Settings." :
      error?.message || "Could not change notifications. Try again.");
  } finally {
    changingAlerts = false;
    drawAlerts();
  }
}

async function toggleProjectAlerts(id) {
  if (!subscribed || changingAlerts) return;
  if (!net.connected) return toast("Reconnect to your laptop first.");
  changingAlerts = true;
  const mute = !S.mutedProjects.includes(id);
  const next = mute ? [...S.mutedProjects, id] : S.mutedProjects.filter((other) => other !== id);
  try {
    const sub = await registration.pushManager.getSubscription();
    if (!sub) throw new Error("Reconnect notifications first.");
    await saveSubscription(sub, next);
    S.mutedProjects = next;
    keep();
    toast(mute ? "Project muted" : "Project alerts on");
  } catch (error) {
    toast(error?.message || "Could not change project alerts.");
  } finally {
    changingAlerts = false;
    drawAlerts();
  }
}

async function clearThreadNotice(threadId) {
  if (!registration?.getNotifications || !threadId) return;
  const list = await registration.getNotifications({ tag: threadId }).catch(() => []);
  for (const n of list) n.close();
}

function updateBadge() {
  if (!shell.loaded || !navigator.setAppBadge) return;
  let total = 0;
  if (subscribed && Notification.permission === "granted") {
    for (const thread of shell.threads.values()) {
      if (!model.isListed(thread) || S.mutedProjects.includes(thread.projectId)) continue;
      const group = model.group(thread);
      if (group === "input" || (group === "done" && model.isUnread(thread))) total++;
    }
  }
  if (total === lastBadge) return;
  lastBadge = total;
  void (total ? navigator.setAppBadge(total) : navigator.clearAppBadge()).catch(() => { lastBadge = undefined; });
}

/* ---------- Toasts ---------- */

let toastTimer;
let toastAction;

function toast(words, options) {
  const opts = typeof options === "function" ? { action: "Undo", onAction: options } : (options ?? {});
  toastAction = opts.onAction;
  const label = opts.action ?? (opts.onAction ? "Undo" : "");
  const el = $("toast");
  el.innerHTML = `<span>${esc(words)}</span>${label ? `<button type="button" class="tap" data-do="toast-act">${esc(label)}</button>` : ""}`;
  el.classList.add("on");
  clearTimeout(toastTimer);
  const ms = opts.ms ?? (label ? 6000 : 3500);
  toastTimer = setTimeout(() => el.classList.remove("on"), ms);
}

const command = (what, payload) =>
  net.ask("orchestration.dispatchCommand", { commandId: uuid(), ...payload }).catch((error) => {
    toast(`${what}. ${error.message}`);
    throw error;
  });

const tell = (what, payload) => void command(what, payload).catch(() => {});

/* ---------- Accounts, Providers & Usage ---------- */

const provider = (id) => config.providers.find((one) => one.instanceId === id);
const isClaude = (id) => provider(id)?.driver === "claudeAgent";

const logo = (id, size = 16) => {
  const driver = provider(id)?.driver;
  const sign = { claudeAgent: "\ue001", codex: "\ue000", cursor: "\ue002" }[driver];
  if (sign) {
    const color = driver === "claudeAgent" ? "var(--claude)" : "var(--t1)";
    return `<span class="brand" style="--s:${size}px;color:${color}">${sign}</span>`;
  }
  const colored = ["antigravity", "gemini", "junie", "kiro", "kimi", "opencode", "vibe"];
  if (colored.includes(driver)) {
    const src = `/phone/official/${driver}.svg`;
    return `<img class="brand" style="--s:${size}px" src="${src}" width="${size}" height="${size}" alt="">`;
  }
  if (!driver || driver === "acp") return `<span class="muted">${icon("bot", size)}</span>`;
  const mask = `url(/phone/agents/${driver}.svg)`;
  return `<span class="brand mark" style="--s:${size}px;color:var(--t1);--m:${mask}"></span>`;
};

function providerShortName(id) {
  const driver = provider(id)?.driver;
  const names = {
    claudeAgent: "Claude",
    codex: "Codex",
    antigravity: "Google",
    copilot: "Copilot",
    cursor: "Cursor",
    gemini: "Gemini CLI",
    opencode: "OpenCode",
    grok: "Grok",
    qwen: "Qwen",
    kimi: "Kimi",
    cline: "Cline",
    kilo: "Kilo",
    droid: "Droid",
    kiro: "Kiro",
    auggie: "Auggie",
    vibe: "Vibe",
    junie: "Junie",
    goose: "Goose",
    acp: "Other agent",
  };
  return names[driver] ?? "";
}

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

/** The slots of Favorites whose account is on, in their rank. As `slots` in `rust-ui/src/picker.rs`. */
function slots() {
  return (config.settings.favorites ?? [])
    .filter((one) => provider(one.provider)?.enabled === true)
    .map((one) => ({ instanceId: one.provider, model: one.model }));
}

/** Saves Favorites in this rank. The rank moves no chats. */
function saveSlots(list) {
  const favorites = list.map((one) => ({ provider: one.instanceId, model: one.model }));
  config.settings = { ...config.settings, favorites };
  net.ask("server.updateSettings", { patch: { favorites } }).catch((error) => {
    toast(`The favorites were not saved. ${error.message}`);
  });
}

function setFavorite(id, slug, on) {
  const all = (config.settings.favorites ?? []).map((one) => ({ instanceId: one.provider, model: one.model }));
  const is = (one) => one.instanceId === id && one.model === slug;
  if (on === all.some(is)) return;
  saveSlots(on ? [...all, { instanceId: id, model: slug }] : all.filter((one) => !is(one)));
}

/** The limits that count for a model of an account: those of its pool where an account has several. */
function readingsFor(id, slug) {
  const groups = model.readingGroups(provider(id)?.usageLimits, Date.now());
  if (groups.length > 1) {
    const gemini = String(slug).startsWith("gemini");
    return (groups.find((group) => group.name.toLowerCase().includes("gemini") === gemini) ?? groups[0]).readings;
  }
  return groups[0]?.readings ?? [];
}

/** The choice that a model of an account makes from the one there is now: its effort stays where the new one has it. */
function choiceFor(now, id, slug) {
  const same = provider(now?.instanceId)?.driver === provider(id)?.driver;
  const options = same ? withoutSize(now)?.options : undefined;
  return { instanceId: id, model: slug, ...(options ? { options } : {}) };
}

function withoutSize(choice) {
  if (!Array.isArray(choice?.options)) return choice;
  return { ...choice, options: choice.options.filter((one) => one.id !== "contextLimit") };
}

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

function newModel(project) {
  const usable = (choice) => (choice && provider(choice.instanceId)?.enabled ? choice : undefined);
  const latest = [...shell.threads.values()].reduce(
    (a, b) => ((at(a?.createdAt) ?? 0) > (at(b.createdAt) ?? 0) ? a : b),
    undefined,
  );
  const first = accounts()[0];
  // Slot 1 of Favorites comes first, as `wanted_model` in `rust-ui/src/sidebar.rs`.
  const slot = slots().find((one) => entryOf(one));
  const wanted =
    usable(slot) ??
    usable(shell.project(project)?.defaultModelSelection) ??
    usable(config.settings.defaultModelSelection) ??
    usable(withoutSize(latest?.modelSelection)) ??
    (first && usualModel(first.instanceId));
  // Chats do not move to another account by themselves, as `new_model` in `rust-ui/src/sidebar.rs`.
  return wanted;
}

function chosen(key) {
  if (key === "new") return S.models.new ?? newModel(fresh.project);
  return S.models[key] ?? shell.threads.get(key)?.modelSelection ?? shell.threads.get(S.open)?.modelSelection;
}

const entryOf = (choice) =>
  provider(choice?.instanceId)?.models?.find(
    (one) => one.slug === choice.model || (Array.isArray(one.aliases) && one.aliases.includes(choice.model)),
  );
const effortOf = (choice) =>
  entryOf(choice)?.capabilities?.optionDescriptors?.find((option) => option.type === "select" && ["effort", "reasoningEffort"].includes(option.id));

function effortValue(choice, option) {
  const set = (Array.isArray(choice.options) ? choice.options : []).find((one) => one.id === option.id)?.value;
  // An effort of the model before that this one does not have counts as none, as in `chosen_option` of the window.
  if (set && (option.options ?? []).some((one) => one.id === set)) return set;
  if (option.id === "effort" || option.id === "reasoningEffort") {
    const slug = String(choice.model ?? "");
    const fromSlug = (option.options ?? []).find((one) => slug.endsWith(`-${one.id}`));
    if (fromSlug) return fromSlug.id;
  }
  return option.options?.find((one) => one.isDefault)?.id;
}

function modelName(choice) {
  if (!choice) return "No model";
  const raw = (entryOf(choice)?.name ?? choice.model).replace(/^(Claude |GPT-)/, "");
  return raw.trim().replace(/\s+\((minimal|low|medium|high|xhigh|extra high|max)\)$/i, "");
}

function usageColor(pct) {
  const lvl = model.usageLevel(pct);
  return lvl === "crit" ? "var(--u-crit)" : lvl === "warn" ? "var(--u-warn)" : "var(--u-ok)";
}

function topUsageOf(id) {
  const list = model.readings(provider(id)?.usageLimits, Date.now());
  if (!list.length) return undefined;
  return list.reduce((a, b) => (b.used > a.used ? b : a), list[0]);
}

function ringBadge(id, size = 24, glyphSize = 12) {
  const top = topUsageOf(id);
  const used = top?.used ?? 0;
  const col = top ? usageColor(used) : "rgba(255,255,255,0.22)";
  return `<span class="ring-badge" style="--rs:${size}px;--u:${used};--rc:${col}">${logo(id, glyphSize)}</span>`;
}

/* ---------- Projects & Connection Dot ---------- */

let glyphs;
const pictures = new Map();
let picturesVersion = 0;

function isAbsolutePath(path) {
  return path.startsWith("/") || path.startsWith("~") || /^[a-zA-Z]:[\\/]/.test(path);
}

/** Resolves a shorthand relative path (missing leading folders) via `projects.searchEntries`, matching `links.rs`. */
async function resolveProjectPath(path, threadId) {
  if (!path || isAbsolutePath(path) || !threadId || !net.connected) return undefined;
  const thread = shell.threads.get(threadId) ?? main?.open.thread;
  const cwd = thread?.worktreePath ?? shell.project(thread?.projectId)?.workspaceRoot;
  if (!cwd) return undefined;
  try {
    const { entries } = await net.ask("projects.searchEntries", { cwd, query: path, limit: 25, kind: "file" });
    const files = (entries ?? []).filter((e) => e.kind !== "directory" && typeof e.path === "string").map((e) => e.path);
    if (files.includes(path)) return path;
    const end = `/${path.replaceAll("\\", "/")}`;
    const fits = files.filter((f) => f.replaceAll("\\", "/").endsWith(end));
    if (!fits.length) return undefined;
    return !path.includes("/") || fits.length === 1 ? fits[0] : undefined;
  } catch {
    return undefined;
  }
}

function pictureEntry(key, resource) {
  const existing = pictures.get(key);
  const expired = existing?.expiresAt && existing.expiresAt - 60_000 < Date.now();
  if ((!existing || expired) && net.connected) {
    const entry = { url: "", state: "loading", expiresAt: 0, resource };
    pictures.set(key, entry);
    const requestUrl = async () => {
      try {
        return await net.ask("assets.createUrl", { resource });
      } catch (firstError) {
        if (resource._tag === "media-file" && resource.path && !isAbsolutePath(resource.path)) {
          const resolved = await resolveProjectPath(resource.path, resource.threadId);
          if (resolved && resolved !== resource.path) {
            return await net.ask("assets.createUrl", { resource: { ...resource, path: resolved } });
          }
        }
        throw firstError;
      }
    };
    requestUrl()
      .then(({ relativeUrl, expiresAt }) => {
        const missing = !relativeUrl || /\/project-favicon-missing(?:$|[?#])/.test(relativeUrl);
        pictures.set(key, {
          url: missing ? "" : relativeUrl,
          state: missing ? "missing" : "ready",
          expiresAt: expiresAt ?? 0,
          resource,
        });
        picturesVersion++;
        changed();
      })
      .catch(() => {
        pictures.set(key, { url: "", state: "error", expiresAt: 0, resource });
        picturesVersion++;
        changed();
      });
  }
  return pictures.get(key) ?? { url: "", state: net.connected ? "loading" : "error", expiresAt: 0, resource };
}

function picture(key, resource) {
  return pictureEntry(key, resource).url;
}

function retryPicture(key) {
  const existing = pictures.get(key);
  if (!existing?.resource) return;
  pictures.delete(key);
  picturesVersion++;
  pictureEntry(key, existing.resource);
  changed();
}

const IMAGE_EXT = /\.(apng|avif|bmp|gif|heic|heif|ico|jfif|jpe?g|png|svg|tiff?|webp)$/i;
const VIDEO_EXT = /\.(avi|m2ts?|m4v|mkv|mov|mp4|ogv|webm|3gp)$/i;
const AUDIO_EXT = /\.(aac|aiff|flac|m4a|mp3|oga|ogg|opus|wav|weba)$/i;
/** Extensions the server serves inline (matching `media::preview_type` in `rust/src/media.rs`). */
const INLINE_PREVIEW_EXT =
  /\.(apng|avif|bmp|heic|heif|gif|ico|jfif|jpe?g|png|svg|tiff?|webp|avi|m2ts?|m4v|mkv|mov|mp4|ogv|webm|3gp|mp3|wav|ogg|oga|flac|aac|m4a|opus|aiff|weba|html?|pdf|ttf|otf|woff2?|zip|jar|tar|gz|tgz|dmg|sqlite3?|db|epub|rtf|ipynb|odt|odp|docx|xlsx|pptx|ods)$/i;

function normalizeFilePath(raw, stripLine = false) {
  let path = String(raw ?? "").trim();
  if (!path) return "";
  path = path.replace(/^(?:file:\/\/|sandbox:)/i, "");
  if (/%[0-9a-f]{2}/i.test(path)) {
    try {
      path = decodeURIComponent(path);
    } catch {
      // Keep original path if percent-encoding is malformed.
    }
  }
  // Collapse Markdown-escaped Windows drive paths like `C:\\Users\\a.png`, keeping UNC `\\host` untouched.
  if (/^[a-zA-Z]:\\\\/.test(path)) path = path.replaceAll("\\\\", "\\");
  if (/^\/[a-zA-Z]:/.test(path)) path = path.slice(1);
  if (stripLine) {
    path = path.replace(/#[Ll]\d+(?:[Cc]\d+)?(?:-[Ll]?\d+(?:[Cc]\d+)?)?$/, "").replace(/:\d+(?:-\d+)?(?::\d+)?$/, "");
  }
  return path;
}

function mediaKind(path, mime = "") {
  const cleanMime = String(mime ?? "").toLowerCase();
  if (cleanMime.startsWith("image/") || IMAGE_EXT.test(path)) return "image";
  if (cleanMime.startsWith("video/") || VIDEO_EXT.test(path)) return "video";
  if (cleanMime.startsWith("audio/") || AUDIO_EXT.test(path)) return "audio";
  return "file";
}

function fileBaseName(path) {
  const parts = String(path ?? "").split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || path || "File";
}

function fileIconFor(name, mime = "") {
  const kind = mediaKind(name ?? "", mime);
  if (kind === "image") return "image";
  if (kind === "video") return "film";
  if (kind === "audio") return "music";
  return "file-text";
}

function sizeName(bytes) {
  const kb = Math.ceil((bytes ?? 0) / 1024);
  if (kb <= 0) return "0 B";
  if (kb < 1024) return `${kb} KB`;
  return `${(kb / 1024).toFixed(1)} MB`;
}

async function openSignedUrl(fetchUrl, label, inline = true) {
  if (!net.connected) return toast("Not connected to your laptop.");
  // Only open a new tab synchronously for inline-viewable files (PDF, media, docs).
  // Attachment downloads trigger directly via `<a download>` so iOS doesn't leave an orphaned blank tab.
  const win = inline ? window.open("", "_blank") : null;
  try {
    const { relativeUrl } = await fetchUrl();
    if (!relativeUrl) throw new Error("No file URL returned.");
    if (win && !win.closed) {
      win.location.href = relativeUrl;
    } else {
      const a = document.createElement("a");
      a.href = relativeUrl;
      if (inline) {
        a.target = "_blank";
        a.rel = "noopener noreferrer";
      } else {
        a.download = label || "";
      }
      document.body.appendChild(a);
      a.click();
      a.remove();
    }
  } catch (error) {
    try {
      win?.close();
    } catch {
      // Ignore close errors.
    }
    toast(`Could not open ${label || "file"}. ${error.message}`);
  }
}

function openFileLink(rawAddress, threadId) {
  const path = normalizeFilePath(rawAddress, true);
  if (!path) return;
  const label = fileBaseName(path);
  const inline = INLINE_PREVIEW_EXT.test(path);
  const ask = async (targetPath, disposition) =>
    net.ask("assets.createUrl", { resource: { _tag: "media-file", threadId: threadId ?? "", path: targetPath, disposition } });
  void openSignedUrl(
    async () => {
      const run = async (targetPath) => {
        if (!inline) return await ask(targetPath, "attachment");
        try {
          return await ask(targetPath, "inline");
        } catch {
          return await ask(targetPath, "attachment");
        }
      };
      try {
        return await run(path);
      } catch (firstError) {
        const resolved = await resolveProjectPath(path, threadId);
        if (resolved && resolved !== path) return await run(resolved);
        throw firstError;
      }
    },
    label,
    inline,
  );
}

function openAttachment(attachmentId, fileName, mimeType) {
  if (!attachmentId) return;
  const inline =
    INLINE_PREVIEW_EXT.test(fileName || "") ||
    /^(image|video|audio)\/|application\/pdf/i.test(mimeType || "");
  void openSignedUrl(
    () =>
      net.ask("assets.createUrl", {
        resource: {
          _tag: "attachment",
          attachmentId,
          ...(fileName ? { fileName } : {}),
          ...(mimeType ? { mimeType } : {}),
          disposition: inline ? "inline" : "attachment",
        },
      }),
    fileName || "file",
    inline,
  );
}

const nameOf = (id) => (id === laptop ? "Home" : (shell.project(id)?.title ?? ""));

let strength = "strong";
function connDot() {
  const label = strength === "strong" ? "Connected" : strength === "weak" ? "Weak connection" : "Poor or lost connection";
  return `<i class="conn-dot ${strength}" role="img" aria-label="${label}"></i>`;
}

function colorHeader(element, id) {
  const project = shell.project(id);
  const color = project && id !== laptop ? model.colorOf(project, barColors) : "";
  element.style.setProperty("--project", color);
  element.classList.toggle("colored", !!color);
}

function badge(id, size = 28, withConn = false) {
  const dot = withConn && strength !== "strong" ? connDot() : "";
  const xs = size <= 16 ? " xs" : "";
  const project = shell.project(id);
  if (id === "all") return `<span class="pi plain${xs}" style="--s:${size}px">${icon("layers", Math.round(size * 0.58))}${dot}</span>`;
  if (id === laptop || !project) return `<span class="pi plain${xs}" style="--s:${size}px">${icon("laptop", Math.round(size * 0.58))}${dot}</span>`;
  const style = `--s:${size}px;--p:${model.colorOf(project, barColors)}`;
  const letters = (text) => `<span class="pi letters${xs}" style="${style}">${esc(text)}${dot}</span>`;
  const own = project.projectIcon;
  if (own?.kind === "emoji") return `<span class="pi emoji${xs}" style="${style}">${esc(own.emoji)}${dot}</span>`;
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
    const sign = code ? `<i>&#x${code};</i>` : icon("folder-code", Math.round(size * 0.58));
    return `<span class="pi${xs}" style="${style}">${sign}${dot}</span>`;
  }
  const address = picture(`project ${project.workspaceRoot} ${project.faviconPath ?? ""}`, {
    _tag: "project-favicon",
    cwd: project.workspaceRoot,
    ...(project.faviconPath ? { path: project.faviconPath } : {}),
  });
  if (address) return `<span class="pi${xs}" style="${style}"><img alt="" src="${esc(address)}">${dot}</span>`;
  return letters(model.monogram(project.title));
}

function syncAppGroup() {
  let g = S.tab;
  if (S.open) {
    const thread = shell.threads.get(S.open) ?? main?.open.thread;
    if (thread) g = model.group(thread);
  }
  $("app").dataset.group = g;
}

/* ---------- Home Screen ---------- */

function rowStatus(thread) {
  const now = model.status(thread);
  const why = esc(thread.ending?.why?.trim() ?? "");
  const since = at(thread.activityRunStartedAt) ?? at(thread.latestRunStartedAt);
  switch (now) {
    case "approval":
      return `<span class="st input"><span class="cut">Approval needed</span></span>`;
    case "input":
      return `<span class="st input"><span class="cut">Asked a question</span></span>`;
    case "action":
      return `<span class="st input"><span class="cut">Action needed</span></span>`;
    case "request":
      return `<span class="st input"><span class="cut">Request waiting</span></span>`;
    case "failed":
      return `<span class="st danger"><span class="cut">Failed</span></span>`;
    case "limited":
      return `<span class="st input"><span class="cut">Usage limit</span></span>`;
    case "stopped":
      return `<span class="st input"><span class="cut">Stopped</span></span>`;
    case "asks":
      return `<span class="st input"><span class="cut">${why || "Asks you"}</span></span>`;
    case "unfinished":
      return `<span class="st input"><span class="cut">${why || "Not finished"}</span></span>`;
    case "unchecked":
      return `<span class="st input"><span class="cut">Needs review</span></span>`;
    case "checking":
      return `<span class="st"><span class="cut">Checking…</span></span>`;
    case "waiting":
      return `<span class="st"><span class="cut">Waiting…</span></span>`;
    case "working":
      return `<span class="st working"><i class="live-dot"></i><span class="cut">Running <time class="num" data-clock="${since ?? Date.now()}"></time></span></span>`;
    case "preparing":
      return `<span class="st working"><i class="live-dot"></i><span class="cut">Preparing <time class="num" data-clock="${since ?? Date.now()}"></time></span></span>`;
    default:
      if (model.hasPlan(thread)) return `<span class="st input"><span class="cut">Plan ready</span></span>`;
      return `<span class="st"><span class="cut">Done</span></span>`;
  }
}

function renderSearchRow() {
  const container = $("search-row");
  if (!container.querySelector("input")) {
    container.innerHTML = `<div class="search-wrap">${icon("search", 16)}<input id="home-search" type="search" placeholder="Search chats" autocomplete="off" autocorrect="off" spellcheck="false" enterkeyhint="search" aria-label="Search chats"><button type="button" class="search-clear" data-do="search-clear" aria-label="Clear search" hidden>${icon("x", 13)}</button></div><button type="button" class="search-cancel" data-do="search-cancel" hidden>Cancel</button>`;
    const input = $("home-search");
    input.oninput = () => {
      searchQuery = input.value;
      updateSearchControls();
      home();
    };
    input.onfocus = () => {
      searchFocused = true;
      updateSearchControls();
    };
    input.onblur = () => {
      searchFocused = false;
      updateSearchControls();
    };
  }
  updateSearchControls();
}

function updateSearchControls() {
  const clearBtn = $("search-row").querySelector('[data-do="search-clear"]');
  const cancelBtn = $("search-row").querySelector('[data-do="search-cancel"]');
  if (clearBtn) clearBtn.hidden = !searchQuery;
  if (cancelBtn) cancelBtn.hidden = !searchFocused && !searchQuery;
}

function threadRowHtml(thread, groupName, allProjects, query, place = "") {
  const isNew = model.isUnread(thread) && groupName !== "archive" && groupName !== "working";
  const archived = model.isArchived(thread);
  const pinned = !!thread.pinnedAt;
  const proj = shell.project(thread.projectId);
  const projName = nameOf(thread.projectId);
  const projDot = proj ? `<i class="proj-dot" style="--p:${model.colorOf(proj, barColors)}"></i>` : "";
  const where = allProjects
    ? `${projDot}<span class="of cut">${query ? highlightMatch(projName, query) : esc(projName)}</span><span>·</span>`
    : "";
  const btwTag = hasThreadBtw(thread.id) ? `<span class="btw-tag">Btw</span>` : "";
  const pinMark = pinned ? `<span class="pin-ic" aria-label="Pinned">${icon("pin", 12)}</span>` : "";
  const titleHtml = query ? highlightMatch(thread.title || "New thread", query) : esc(thread.title || "New thread");
  const canUnread = model.canBeUnread(thread);
  const unreadLabel = isNew ? "Read" : "Unread";
  return `<div class="swipe-row${place}" data-row-id="${esc(thread.id)}" style="--rg:var(--${groupName === "working" ? "work" : groupName === "archive" ? "arch" : groupName})">
    <div class="swipe-bg" aria-hidden="true">
      ${canUnread ? `<button type="button" class="swipe-act unread" data-row-unread="${esc(thread.id)}">${icon("circle-dot", 18)}<span>${unreadLabel}</span></button>` : "<span></span>"}
      <span class="swipe-reveal">${icon(archived ? "archive-restore" : "archive", 20)}<span>${archived ? "Restore" : "Archive"}</span></span>
    </div>
    <div class="swipe-face">
      <button type="button" class="row${isNew ? " new" : ""}${thread.id === S.last ? " last" : ""}" data-open="${esc(thread.id)}">
        <span class="unread-col">${isNew ? '<i class="unread-dot"></i>' : ""}</span>
        <span class="provider-tile">${logo(thread.modelSelection?.instanceId, 18)}</span>
        <span class="row-body">
          <span class="row-title cut">${titleHtml}</span>
          <span class="row-sub">${where}${rowStatus(thread)}${btwTag}</span>
        </span>
        <span class="row-meta">${pinMark}<time class="num" data-ago="${model.activeAt(thread)}"></time></span>
      </button>
    </div>
  </div>`;
}

function mostUsedAccount() {
  const list = accounts();
  if (!list.length) return undefined;
  let best = list[0];
  let bestPct = -1;
  for (const acc of list) {
    const top = topUsageOf(acc.instanceId);
    const pct = top?.used ?? -1;
    if (pct > bestPct) {
      bestPct = pct;
      best = acc;
    }
  }
  return { id: best.instanceId, pct: bestPct };
}

/** A point on the usage circle, at an angle in degrees from the right going clockwise. */
function ringPoint(angle) {
  const rad = (angle * Math.PI) / 180;
  return `${(18 + 15 * Math.cos(rad)).toFixed(2)} ${(18 + 15 * Math.sin(rad)).toFixed(2)}`;
}

/**
 * One circle for an account's limits, as ChatGPT shows them: the 5-hour limit fills the top half and the weekly one
 * the bottom half, both from the left. The middle says the 5-hour use, or the weekly one once that reaches 90%.
 */
function splitRing(id) {
  const list = model.readings(provider(id)?.usageLimits, Date.now());
  const five = list.find((one) => one.name === "5-hour") ?? list[0];
  const week = list.find((one) => one.name === "Weekly") ?? list.find((one) => one !== five);
  const shown = week && week.used >= 90 ? week : (five ?? week);
  const gap = 9;
  const half = (Math.PI * 15 * (180 - 2 * gap)) / 180;
  const top = `M ${ringPoint(180 + gap)} A 15 15 0 0 1 ${ringPoint(360 - gap)}`;
  const bottom = `M ${ringPoint(180 - gap)} A 15 15 0 0 0 ${ringPoint(gap)}`;
  const arc = (path, reading) =>
    `<path d="${path}" class="ring-track"/>${
      reading ? `<path d="${path}" stroke="${usageColor(reading.used)}" stroke-dasharray="${half.toFixed(2)}" stroke-dashoffset="${(half * (1 - reading.used / 100)).toFixed(2)}"/>` : ""
    }`;
  const middle = shown ? `<span class="num" style="color:${usageColor(shown.used)}">${shown.used}<small>%</small></span>` : "";
  return `<span class="split-ring"><svg viewBox="0 0 36 36" aria-hidden="true">${arc(top, five)}${arc(bottom, week)}</svg>${middle}</span>`;
}

function usageButton(id) {
  const list = model.readings(provider(id)?.usageLimits, Date.now());
  const said = list.map((one) => `${one.name} ${one.used}%`).join(", ");
  return `<button type="button" class="usage-trigger tap" data-do="usage" aria-label="AI usage${said ? `: ${said}` : ""}">${logo(id, 14)}${splitRing(id)}</button>`;
}

let lastHomeScope = "";
function home() {
  if (S.project !== "all" && shell.loaded && !shell.project(S.project)) S.project = "all";
  syncAppGroup();
  const all = S.project === "all";
  const only = all ? undefined : S.project;
  const [, groupIcon, , emptyTitle, emptySub, emptyScene] = GROUPS[S.tab];
  const scopeKey = `${S.project}|${S.tab}|${searchQuery.trim()}`;
  const animateList = lastHomeScope === scopeKey && !S.open;
  lastHomeScope = scopeKey;

  // Header
  colorHeader($("head"), only);
  // The account a new chat here would use, as in the usage sheet.
  const homeAccount = newModel(all ? laptop : S.project)?.instanceId ?? mostUsedAccount()?.id;
  const usageBtn = homeAccount ? usageButton(homeAccount) : "";
  fill(
    $("head"),
    // Only shows the project: the button at the bottom left changes it.
    `<span class="switch-btn">${badge(S.project, 28, true)}<span class="switch-text"><span class="cut">${esc(all ? "All projects" : nameOf(S.project))}</span></span></span><span class="grow"></span>${usageBtn}`,
  );

  // Large title
  const lists = Object.fromEntries(model.GROUPS.map((name) => [name, shell.inGroup(name, only)]));
  const currentList = lists[S.tab];
  const q = searchQuery.trim();
  if (q) {
    const found = shell.searchThreads(q, only, nameOf);
    const rows = [];
    for (const { group: gName, threads } of found) {
      const col = gName === "working" ? "var(--work)" : gName === "archive" ? "var(--arch)" : `var(--${gName})`;
      rows.push([
        `cap:${gName}`,
        `<div class="search-cap" style="--cg:${col}"><i></i><span>${esc(GROUPS[gName][0])} · <span class="num">${threads.length}</span></span></div>`,
      ]);
      for (const t of threads) rows.push([t.id, threadRowHtml(t, gName, true, q)]);
    }
    if (!rows.length) {
      rows.push([
        "empty-search",
        `<div class="empty-state">${emptyMark("search", "search")}<b>No matches</b><p>Try a different title or project name.</p></div>`,
      ]);
    }
    patch($("group"), rows);
  } else {
    const most = ARCHIVE_PAGE + more;
    const shown = currentList.slice(0, most);
    let rows;
    if (all) {
      // Projects follow the order of their newest thread.
      const byProject = new Map();
      for (const thread of shown) {
        const id = thread.projectId ?? "";
        if (!byProject.has(id)) byProject.set(id, []);
        byProject.get(id).push(thread);
      }
      rows = [];
      for (const [id, threads] of byProject) {
        const count = currentList.filter((thread) => (thread.projectId ?? "") === id).length;
        rows.push([
          `proj:${id}`,
          `<button type="button" class="proj-head tap" data-project="${esc(id)}"><span class="proj-badge">${badge(id, 18)}</span><b class="cut">${esc(nameOf(id))}</b><span class="num">${count}</span></button>`,
        ]);
        threads.forEach((thread, at) =>
          rows.push([
            thread.id,
            threadRowHtml(thread, S.tab, false, "", at === threads.length - 1 ? " in-proj end" : " in-proj"),
          ]),
        );
      }
    } else {
      rows = shown.map((t) => [t.id, threadRowHtml(t, S.tab, false, "")]);
    }
    if (!currentList.length) {
      rows.push([
        `empty-${S.tab}`,
        `<div class="empty-state">${emptyMark(shell.loaded ? emptyScene : net.connected ? "work" : "offline", groupIcon)}<b>${shell.loaded ? esc(emptyTitle) : "Loading…"}</b><p>${shell.loaded ? esc(emptySub) : "Connecting to your laptop."}</p></div>`,
      ]);
    }
    if (currentList.length > most) {
      rows.push(["more", `<button type="button" class="load-more tap" data-do="more">Show more</button>`]);
    }
    patch($("group"), rows, animateList);
  }

  renderSearchRow();

  // The project is chosen at the bottom, within reach of the thumb, above the tabs.
  const pick = $("project-pick");
  const color = only && shell.project(only) && only !== laptop ? model.colorOf(shell.project(only), barColors) : "";
  pick.style.setProperty("--project", color || "var(--t2)");
  pick.classList.toggle("colored", !!color);
  fill(pick, `${badge(S.project, 20)}<span class="cut">${esc(all ? "All projects" : nameOf(S.project))}</span>${icon("chevron-up", 14)}`);

  renderTabs();
  tick();
}

/**
 * The chat that was open in each group when another group's tab was chosen, so that its tab opens it again, as the
 * tabs of a phone app keep their own place. Going back to the list of that group forgets it.
 */
const keptChats = {};
/** Set while a tab leaves a chat, so that leaving does not forget the chat just kept. */
let keepingChat = false;

function keepChat(group, id) {
  keptChats[group] = id;
  keepingChat = true;
}

function keptChat(group) {
  const id = keptChats[group];
  const thread = id && shell.threads.get(id);
  if (thread && model.group(thread) === group) return id;
  delete keptChats[group];
  return undefined;
}

/** Slides a group's list in from the side of its tab, as the pages of a phone app's tab bar do. */
function slideIn(element, from, to) {
  if (reducedMotion.matches || from === to || !element.animate) return;
  const side = TABS.indexOf(to) > TABS.indexOf(from) ? 1 : -1;
  element.animate(
    [
      { transform: `translateX(${side * 24}%)`, opacity: 0.35 },
      { transform: "translateX(0)", opacity: 1 },
    ],
    { duration: 260, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
  );
}

function renderTabs() {
  const only = S.project === "all" ? undefined : S.project;
  const bar = $("tabs");
  const counts = shell.badgeCounts(only);
  const active = $("ideas-page").hidden ? $("app").dataset.group : "ideas";
  const tabIndex = TABS.indexOf(active);
  if (!bar.children.length) {
    const buttons = TABS.map((one) => {
      const [label, mark, short] = GROUPS[one];
      const badgeCls = one === "archive" ? "" : one;
      return `<button type="button" class="tab tap" role="tab" aria-label="${esc(label)}" aria-selected="${one === active}" data-tab="${one}">${icon(mark, 20)}<span>${esc(short)}</span><em class="badge num ${badgeCls}"></em></button>`;
    }).join("");
    bar.innerHTML = `<div class="tab-pill" style="--i:${tabIndex}"></div>${buttons}`;
  }
  const pill = bar.querySelector(".tab-pill");
  if (pill) pill.style.setProperty("--i", String(tabIndex));
  for (const button of bar.querySelectorAll(".tab")) {
    const name = button.dataset.tab;
    button.setAttribute("aria-selected", String(name === active));
    const badgeEl = button.querySelector(".badge");
    const count = counts[name] ?? 0;
    const nextText = count > 0 ? String(count) : "";
    if (badgeEl.textContent !== nextText) {
      badgeEl.textContent = nextText;
      if (nextText && !S.open) {
        badgeEl.classList.remove("pop");
        void badgeEl.offsetWidth;
        badgeEl.classList.add("pop");
      }
    }
  }
}

/* ---------- Conversation Renderer (Talk) ---------- */

const recentTalks = new Map();

class Talk {
  constructor(id, element, painted, isSide = false) {
    Object.assign(this, { id, element, painted, isSide });
    this.open = new model.Conversation();
    const cached = id && recentTalks.get(id);
    if (cached) {
      this.preview = new model.Conversation();
      this.preview.apply(cached);
      this.ready = true;
    }
    this.opened = new Set();
    this.outputs = new Map();
    this.pending = [];
    this.sends = new Map();
    this.words = new Map();
    this.rawText = new Map();
    this.instant = new WeakSet();
    this.reveals = new Map();
    this.motion = reducedMotion;
    this.stick = true;
    this.showToBottom = false;
    this.hasNewContent = false;
    element.rows = undefined;
    element.innerHTML = "";
    this.onInteract = (event) => {
      this.stopSendScroll();
      if (!this.reveals.size) return;
      if (event.target?.closest?.(".ai")) this.showWhole();
    };
    element.addEventListener("pointerdown", this.onInteract, { passive: true });
    let scrollRaf = 0;
    element.onscroll = () => {
      if (scrollRaf) return;
      scrollRaf = requestAnimationFrame(() => {
        scrollRaf = 0;
        if (this.closed || this.sendFrame !== undefined) return;
        const left = element.scrollHeight - element.clientHeight - element.scrollTop;
        this.stick = left < 80;
        const shouldShow = left > 240;
        if (this.stick) this.hasNewContent = false;
        if (!this.isSide) {
          if (shouldShow !== this.showToBottom || this.stick) {
            this.showToBottom = shouldShow;
            renderToBottom();
          }
        }
        if (element.scrollTop < 500) this.older();
      });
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
        } else if (!this.stick && !this.isSide && (change.kind === "text-delta" || change.kind === "event")) {
          this.hasNewContent = true;
          renderToBottom();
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
    this.stopSendScroll();
    this.arrival?.cancel();
    cancelAnimationFrame(this.frame);
    this.reveals.clear();
    this.end?.();
    this.element.onscroll = null;
    this.element.removeEventListener("pointerdown", this.onInteract);
  }

  showWhole() {
    for (const reveal of this.reveals.values()) reveal.finish();
    this.reveals.clear();
  }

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

  async askDetail(item, stamp) {
    const itemId = item.id;
    const request = { state: "loading", stamp };
    this.outputs.set(itemId, request);
    try {
      if (!net.connected) throw new Error("Waiting for your laptop.");
      const data = await net.ask("orchestration.getTurnItem", { threadId: this.id, itemId });
      if (!data) throw new Error("This step is unavailable.");
      // The image will load through its signed URL. Do not keep its base64 copy in the chat.
      if (item.type === "dynamic_tool") {
        const blocks = data.output?.content ?? data.output;
        for (const block of Array.isArray(blocks) ? blocks : [blocks]) {
          if (block?.type !== "image") continue;
          delete block.data;
          if (block.source?.type === "base64") delete block.source.data;
          if (block.file) delete block.file.base64;
        }
      }
      Object.assign(request, { state: "ready", data });
    } catch (error) {
      Object.assign(request, { state: "error", error: error?.message || "Could not load details." });
    }
    if (!this.closed && this.outputs.get(itemId) === request) this.changed();
  }

  detailHtml(item, inset) {
    const cls = `detail${inset ? " inset" : ""}`;
    if (item.type === "reasoning") {
      const paras = (item.text ?? "")
        .split(/\n{2,}/)
        .map((p) => p.trim())
        .filter(Boolean)
        .map((para) => {
          const isHead = para.startsWith("#");
          const clean = para.replace(/^[# ]+/, "");
          const parts = clean.split("**").map((seg, i) => (isHead || i % 2 === 1 ? `<b>${esc(seg)}</b>` : esc(seg)));
          return `<p>${parts.join("")}</p>`;
        })
        .join("");
      const done = model.itemRuns(item) || item.streaming
        ? ""
        : `<div class="thought-done">${icon("circle-check", 15)}<span>Done</span></div>`;
      return `<div class="${cls} thought"><div class="thought-body">${paras || "<p>Thinking…</p>"}</div>${done}</div>`;
    }

    if (item.type === "todo_list") {
      const steps = item.steps ?? [];
      const lines = steps
        .map((step) => {
          const st = step.status;
          const mark = st === "completed" ? "✓" : st === "in_progress" ? "→" : "·";
          const txt = step.text ?? step.step ?? "";
          return `<div class="todo-line ${esc(st || "pending")}"><span>${mark}</span><span class="grow">${esc(txt)}</span></div>`;
        })
        .join("");
      return `<div class="${cls}"><div class="detail-box">${lines || '<span class="subtle">No tasks</span>'}</div></div>`;
    }

    if (item.type === "user_input_request") {
      const answersMap = item.questionAnswer?.answers ?? {};
      const blocks = (item.questions ?? [])
        .map((q) => {
          const ans = answersMap[q.id];
          const ansText = Array.isArray(ans) ? ans.join(", ") : ans;
          return `<div class="detail-qa"><div class="detail-q">${esc(q.question || q.header || "Question")}</div>${ansText ? `<div class="detail-a">${esc(ansText)}</div>` : ""}</div>`;
        })
        .join("");
      return `<div class="${cls}"><div class="detail-box">${blocks || '<span class="subtle">Input requested</span>'}</div></div>`;
    }

    if (["system_notice", "run_interrupt_result", "notification"].includes(item.type)) {
      const msg = item.message || item.summary || item.text || "";
      return `<div class="${cls}"><div class="detail-box"><pre class="detail-pre">${esc(msg || "No details.")}</pre></div></div>`;
    }

    const stamp = model.itemRuns(item) ? "live" : `${item.status}:${item.updatedAt ?? item.completedAt ?? ""}`;
    if (this.outputs.get(item.id)?.stamp !== stamp) void this.askDetail(item, stamp);
    const fetched = this.outputs.get(item.id);
    const full = fetched.data ?? item;
    const parts = [];
    const cmdInput = item.type === "command_execution" ? (full.input || item.input || "") : "";
    if (cmdInput) parts.push(`$ ${cmdInput}`);

    let rawOutput = "";
    let isDiff = false;
    const toolImages = [];

    if (fetched.state === "ready") {
      const outVal = full?.output;
      const blocks = Array.isArray(outVal) ? outVal : Array.isArray(outVal?.content) ? outVal.content : outVal?.type === "image" ? [outVal] : null;
      if (blocks && item.type === "dynamic_tool") {
        let imgIndex = 0;
        const textBits = [];
        for (const block of blocks) {
          if (block?.type === "image") {
            if (block.source && block.source.type !== "base64") continue;
            const mediaType = String(block.source?.media_type ?? block.file?.type ?? block.mimeType ?? "").toLowerCase();
            if (["image/gif", "image/jpeg", "image/png", "image/webp"].includes(mediaType) && imgIndex < 8) {
              const key = `tool-img ${this.id} ${item.id} ${imgIndex}`;
              const entry = pictureEntry(key, { _tag: "tool-output-image", threadId: this.id ?? "", itemId: item.id, index: imgIndex });
              toolImages.push({ key, entry, index: imgIndex });
              imgIndex++;
            }
          } else if (typeof block === "string") {
            textBits.push(block);
          } else if (typeof block?.text === "string" && block.text.trim()) {
            textBits.push(block.text);
          } else if (block && typeof block === "object") {
            textBits.push(JSON.stringify(block, null, 2));
          }
        }
        rawOutput = textBits.join("\n\n");
      } else {
        const fields = ["diffStr", "diff", "patch", "output", "aggregatedOutput", "result", "results", "message", "summary", "query", "patterns", "prompt", "input"];
        for (const field of fields) {
          const val = full[field];
          if (val == null || (field === "input" && val === cmdInput)) continue;
          rawOutput = typeof val === "string" ? val : JSON.stringify(val, null, 2);
          if (!rawOutput.trim()) continue;
          isDiff = ["diffStr", "diff", "patch"].includes(field);
          break;
        }
        if (!rawOutput.trim() && item.type === "file_change" && (full.oldStr || full.newStr)) {
          isDiff = true;
          rawOutput = [
            ...(full.oldStr ? full.oldStr.split("\n").map((line) => "-" + line) : []),
            ...(full.newStr ? full.newStr.split("\n").map((line) => "+" + line) : []),
          ].join("\n");
        }
      }
      if (full.outputExpired) rawOutput = "This output has expired.";
      if (!rawOutput.trim() && !toolImages.length) rawOutput = model.itemRuns(item) ? "Running…" : "No output";
    }

    if (item.type === "dynamic_tool" && full.input && fetched.state === "ready") {
      const input = typeof full.input === "string" ? full.input : JSON.stringify(full.input, null, 2);
      if (input !== rawOutput && input !== "{}") parts.push(input);
    }
    if (rawOutput) parts.push(rawOutput);
    const combined = parts.join("\n\n").trimEnd();
    const truncated = combined.length > 20_000;
    const shownText = truncated ? `${combined.slice(0, 20_000)}\n… (truncated)` : combined;
    const copyKey = `detail:${item.id}`;
    if (shownText) this.rawText.set(copyKey, combined);

    const imgHtml = toolImages.length
      ? `<div class="detail-imgs">${toolImages
          .map(({ key, entry, index }) => {
            if (entry.state === "ready") {
              return `<button type="button" class="img-tap ai-img-btn" data-preview-img="${esc(entry.url)}" data-preview-name="Image ${index + 1}"><img src="${esc(entry.url)}" alt="Image ${index + 1}" loading="lazy"></button>`;
            }
            if (entry.state === "loading") {
              return `<span class="ai-img-box loading">${icon("image", 18)}<span>Loading image…</span></span>`;
            }
            return `<button type="button" class="ai-img-box error tap" data-retry-pic="${esc(key)}">${icon("refresh-cw", 15)}<span>Tap to retry image</span></button>`;
          })
          .join("")}</div>`
      : "";

    const preInner = isDiff ? formatDiffLines(shownText) : esc(shownText);
    let bodyHtml = shownText ? `<pre class="detail-pre">${preInner}</pre>` : "";
    if (fetched.state === "loading") {
      bodyHtml += '<div class="detail-state"><span class="shimmer" data-text="Loading…">Loading…</span></div>';
    } else if (fetched.state === "error") {
      bodyHtml += `<button type="button" class="detail-retry tap" data-retry-detail="${esc(item.id)}">${icon("refresh-cw", 14)}<span>${esc(fetched.error)} · Tap to retry</span></button>`;
    } else bodyHtml += imgHtml;

    const copyBtn = shownText
      ? `<button type="button" class="detail-copy tap" data-copy-msg="${esc(copyKey)}" aria-label="Copy output">${icon("copy", 13)}<span>Copy</span></button>`
      : "";
    return `<div class="${cls}"><div class="detail-box">${copyBtn}${bodyHtml}</div></div>`;
  }

  markdown(item, text) {
    const known = this.words.get(item.id);
    if (known?.text === text && known?.pv === picturesVersion) return known.html;
    const threadId = this.id ?? "";
    const html = markdown(text, {
      media: (target, label) => {
        const path = normalizeFilePath(target, false);
        if (!path || path.startsWith("//")) return "";
        const kind = mediaKind(path);
        const name = label?.trim() || fileBaseName(path);
        if (kind === "file") {
          return `<button type="button" class="me-file tap" data-open-file="${esc(path)}">${icon(fileIconFor(name), 15)}<span class="cut">${esc(name)}</span>${icon("external-link", 13)}</button>`;
        }
        const key = `media ${item.id} ${path}`;
        const entry = pictureEntry(key, { _tag: "media-file", threadId, path, disposition: "inline" });
        if (kind === "video") {
          if (entry.state === "ready") {
            return `<span class="ai-media"><video class="ai-video" src="${esc(entry.url)}" controls playsinline preload="metadata" data-media-path="${esc(path)}" data-media-name="${esc(name)}"></video></span>`;
          }
          if (entry.state === "loading") {
            return `<span class="ai-img-box loading">${icon("film", 20)}<span>Loading ${esc(name)}…</span></span>`;
          }
          return `<button type="button" class="me-file tap" data-open-file="${esc(path)}">${icon("film", 15)}<span class="cut">${esc(name)}</span>${icon("external-link", 13)}</button>`;
        }
        if (kind === "audio") {
          if (entry.state === "ready") {
            return `<span class="ai-media"><audio class="ai-audio" src="${esc(entry.url)}" controls preload="metadata" data-media-path="${esc(path)}" data-media-name="${esc(name)}"></audio></span>`;
          }
          if (entry.state === "loading") {
            return `<span class="ai-img-box loading">${icon("music", 20)}<span>Loading ${esc(name)}…</span></span>`;
          }
          return `<button type="button" class="me-file tap" data-open-file="${esc(path)}">${icon("music", 15)}<span class="cut">${esc(name)}</span>${icon("external-link", 13)}</button>`;
        }
        if (entry.state === "ready") {
          return `<span class="ai-media"><button type="button" class="img-tap ai-img-btn" data-preview-img="${esc(entry.url)}" data-preview-name="${esc(name)}"><img src="${esc(entry.url)}" alt="${esc(name)}" loading="lazy"></button></span>`;
        }
        if (entry.state === "loading") {
          return `<span class="ai-img-box loading">${icon("image", 20)}<span>Loading photo…</span></span>`;
        }
        return `<button type="button" class="ai-img-box error tap" data-retry-pic="${esc(key)}">${icon("refresh-cw", 16)}<span>Could not load ${esc(name)} · Tap to retry</span></button>`;
      },
    });
    this.words.set(item.id, { text, html, pv: picturesVersion });
    return html;
  }

  stopSendScroll() {
    cancelAnimationFrame(this.sendFrame);
    this.sendFrame = undefined;
  }

  // Follow the changing bottom as the pending bubble gains its status and live row.
  scrollForSend() {
    const el = this.element;
    if (!this.stick || !this.ready || el.scrollHeight <= el.clientHeight) return;
    this.stopSendScroll();
    let from = el.scrollTop;
    let target = el.scrollHeight - el.clientHeight;
    const sentAt = performance.now();
    let start = sentAt;
    const step = (now) => {
      const bottom = el.scrollHeight - el.clientHeight;
      // Ease in a late delivery label, but let streaming replies resume normal scrolling.
      if (now - sentAt < 300 && Math.abs(bottom - target) > 8) {
        from = el.scrollTop;
        target = bottom;
        start = now;
      }
      const progress = Math.max(0, (now - start) / 300);
      if (progress >= 1 || this.motion.matches || !this.stick) {
        this.sendFrame = undefined;
        if (this.stick) el.scrollTop = bottom;
        return;
      }
      const remaining = Math.min(el.clientHeight * 0.7, Math.max(0, bottom - from));
      el.scrollTop = bottom - remaining * (1 - progress) ** 2 * (1 + 2 * progress);
      this.sendFrame = requestAnimationFrame(step);
    };
    this.sendFrame = requestAnimationFrame(step);
  }

  // The server can replace the pending bubble before the lift finishes.
  liftSent(visible, items) {
    if (this.motion.matches) this.sends.clear();
    if (!this.sends.size || this.preview) return;
    const lift = (id, key) => {
      if (!this.sends.has(id)) return;
      const node = this.element.rows.get(key)?.node;
      if (!node) return;
      const current = this.sends.get(id);
      if (current) {
        if (current.effect.target !== node) current.effect.target = node;
        return;
      }
      this.scrollForSend();
      const animation = node.animate(
        [
          { transform: "translateY(40px)", opacity: 0, easing: "cubic-bezier(0.25, 0.1, 0.25, 1)" },
          { opacity: 1, offset: 0.55 },
          { transform: "translateY(0)", opacity: 1 },
        ],
        320,
      );
      this.sends.set(id, animation);
      animation.onfinish = animation.oncancel = () => this.sends.delete(id);
    };
    for (const one of this.pending) lift(one.id, `sent ${one.id}`);
    for (const row of visible) {
      if (row.kind === "person") lift(items[row.place].messageId, row.key);
    }
  }

  paint() {
    const { element } = this;
    const open = this.preview ?? this.open;
    const { items } = open;
    const root = shell.project(open.thread?.projectId)?.workspaceRoot;
    const visible = model.rows(open, this.opened);

    // Find the last assistant text row of each finished run so we attach copy + timestamp actions.
    const lastTextByRun = new Map();
    for (const row of visible) {
      if (row.kind === "text") {
        const item = items[row.place];
        const run = open.runs.get(item.runId);
        const live = run && ["preparing", "starting", "running", "waiting"].includes(run.status);
        if (!live && !item.streaming) lastTextByRun.set(item.runId ?? row.key, row.key);
      }
    }
    const footerRows = new Set(lastTextByRun.values());

    this.rawText.clear();
    const rows = visible.map((row) => [row.key, this.html(row, items, root, open, footerRows.has(row.key))]);
    this.pending = this.pending.filter(
      ({ id }) => !items.some((item) => item.messageId === id) && ![...open.runs.values()].some((run) => run.userMessageId === id),
    );
    for (const one of this.pending) {
      rows.push([`sent ${one.id}`, `<div class="me waits"><p>${plain(one.text)}</p></div>`]);
    }
    const loading = this.id && !open.loaded;
    if (!rows.length) {
      if (loading) rows.push(["loading", '<p class="chat-loading" role="status"><span class="shimmer" data-text="Loading…">Loading…</span></p>']);
      else if (this.isSide) {
        rows.push([
          "hint",
          `<div class="btw-empty"><span class="ic">${icon("messages-square", 26)}</span><b>Ask on the side</b><p>The main chat keeps going. Collapse anytime, or add this back when you're ready.</p></div>`,
        ]);
      }
    }

    const before = element.rows;
    const heights = new Map();
    const prevTexts = new Map();
    if (!this.motion.matches && this.ready && !this.preview) {
      for (const [key, html] of rows) {
        const old = before?.get(key);
        if (old && old.html !== html && old.node.classList.contains("ai")) {
          if (!this.reveals.has(key)) {
            heights.set(key, old.node.getBoundingClientRect().height);
            prevTexts.set(key, visibleProse(old.node));
          } else {
            this.reveals.get(key).finish();
          }
        }
      }
    }
    const animateRows = this.ready && !this.preview && !!this.flowNext;
    this.flowNext = false;
    patch(element, rows, animateRows);
    this.liftSent(visible, items);
    this.reveal(visible, items, before, heights, prevTexts);
    if (open.loaded && !this.ready) {
      this.ready = true;
      if (!this.motion.matches) {
        this.arrival = element.animate([{ opacity: 0 }, { opacity: 1 }], {
          duration: 100,
          easing: "cubic-bezier(0.4, 0, 0.2, 1)",
        });
      }
    }
    if (this.stick && this.sendFrame === undefined) element.scrollTop = element.scrollHeight;
    tick();
    this.painted?.();
  }

  reveal(rows, items, before, heights, prevTexts) {
    const now = performance.now() / 1000;
    const next = new Map();
    for (const { key, kind: rowKind, place } of rows) {
      if (rowKind !== "text") continue;
      const entry = this.element.rows.get(key);
      const node = entry?.node;
      if (!node) continue;
      const active = this.reveals.get(key);
      const old = before?.get(key)?.node;
      if (!entry.patched && node === old) {
        if (active) next.set(key, active);
      } else if (!this.motion.matches && this.ready && !this.preview && (!this.instant.has(items[place]) || active)) {
        const baseline = active ?? (prevTexts.has(key) ? { text: prevTexts.get(key), height: heights.get(key) } : undefined);
        const reveal = new ReplyReveal(node, baseline, now);
        if (reveal.active) next.set(key, reveal);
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
    if (this.stick && this.sendFrame === undefined) this.element.scrollTop = this.element.scrollHeight;
    if (this.reveals.size) this.frame = requestAnimationFrame(this.animate);
  };

  html(row, items, root, open, showFooter) {
    const item = items[row.place];
    switch (row.kind) {
      case "person": {
        const label = model.delivery(items, row.place);
        const pendingSteer = item.status === "pending" && label === "Read at the next step";
        const canReadNow = pendingSteer && item.runId && isClaude(open.thread?.modelSelection?.instanceId);
        const now = canReadNow
          ? `<button type="button" class="read-now" data-now="${esc(item.runId)}">Read now</button>`
          : "";
        const imgs = [];
        const mediaEls = [];
        const fileChips = [];
        for (const file of item.attachments ?? []) {
          const fname = file.name ?? "File";
          const mKind = file.type === "image" ? "image" : mediaKind(fname, file.mimeType);
          if (mKind === "image") {
            const key = `file ${file.id}`;
            const entry = pictureEntry(key, { _tag: "attachment", attachmentId: file.id, fileName: fname, mimeType: file.mimeType, disposition: "inline" });
            if (entry.state === "ready") {
              imgs.push(
                `<button type="button" class="img-tap" data-preview-img="${esc(entry.url)}" data-preview-name="${esc(fname)}"><img alt="${esc(fname)}" src="${esc(entry.url)}" loading="lazy"></button>`,
              );
            } else if (entry.state === "loading") {
              imgs.push(`<span class="me-img-state loading" aria-label="Loading photo">${icon("image", 20)}</span>`);
            } else {
              imgs.push(
                `<button type="button" class="me-img-state error tap" data-retry-pic="${esc(key)}" aria-label="Retry loading photo">${icon("refresh-cw", 18)}<span class="cut">${esc(fname)}</span></button>`,
              );
            }
          } else if (mKind === "video" || mKind === "audio") {
            const key = `file ${file.id}`;
            const entry = pictureEntry(key, { _tag: "attachment", attachmentId: file.id, fileName: fname, mimeType: file.mimeType, disposition: "inline" });
            if (entry.state === "ready") {
              const tag = mKind === "video"
                ? `<video class="ai-video" src="${esc(entry.url)}" controls playsinline preload="metadata" data-media-att="${esc(file.id)}" data-media-name="${esc(fname)}" data-media-mime="${esc(file.mimeType ?? "")}"></video>`
                : `<audio class="ai-audio" src="${esc(entry.url)}" controls preload="metadata" data-media-att="${esc(file.id)}" data-media-name="${esc(fname)}" data-media-mime="${esc(file.mimeType ?? "")}"></audio>`;
              mediaEls.push(`<span class="me-media">${tag}</span>`);
            } else {
              fileChips.push(
                `<button type="button" class="me-file tap" data-open-attachment="${esc(file.id)}" data-file-name="${esc(fname)}" data-file-mime="${esc(file.mimeType ?? "")}">${icon(fileIconFor(fname, file.mimeType), 15)}<span class="cut">${esc(fname)}</span>${icon("external-link", 13)}</button>`,
              );
            }
          } else {
            fileChips.push(
              `<button type="button" class="me-file tap" data-open-attachment="${esc(file.id)}" data-file-name="${esc(fname)}" data-file-mime="${esc(file.mimeType ?? "")}">${icon(fileIconFor(fname, file.mimeType), 15)}<span class="cut">${esc(fname)}</span>${icon("external-link", 13)}</button>`,
            );
          }
        }
        const imgGrid = imgs.length ? `<div class="me-imgs${imgs.length === 1 ? " one" : ""}">${imgs.join("")}</div>` : "";
        const mediaRow = mediaEls.length ? `<div class="me-medias">${mediaEls.join("")}</div>` : "";
        const filesRow = fileChips.length ? `<div class="me-files">${fileChips.join("")}</div>` : "";
        const rawText = item.text?.trim() ?? "";
        const { quote, body } = splitReference(rawText);
        const text = body.trim();
        if (text) this.rawText.set(row.key, text);
        const quoteHtml = quote ? `<div class="me-quote cut">${esc(quote)}</div>` : "";
        const words = text || quote ? `<div class="me-bubble" data-me-bubble="1">${quoteHtml}${text ? `<p>${plain(text)}</p>` : ""}</div>` : "";
        const meta = label
          ? `<div class="me-meta${item.status === "failed" ? " bad" : ""}"><span>${esc(label === "Read at the next step" ? "Waits for the next step" : label)}</span>${now ? `<span>·</span>${now}` : ""}</div>`
          : "";
        const time = model.clockTime(item.createdAt ?? item.startedAt);
        const tools = text
          ? `<div class="me-tools">${time ? `<span class="num">${esc(time)}</span>` : ""}<button type="button" class="me-copy tap" data-copy-msg="${esc(row.key)}">${icon("copy", 13)}<span>Copy</span></button></div>`
          : "";
        return `<div class="me${pendingSteer ? " pending-steer" : ""}">${imgGrid}${mediaRow}${filesRow}${words}${meta}${tools}</div>`;
      }
      case "text": {
        this.rawText.set(row.key, item.text ?? "");
        let footer = "";
        if (showFooter) {
          const run = open.runs.get(item.runId);
          const interrupted =
            item.status === "interrupted" ||
            run?.status === "interrupted" ||
            open.items.some((one) => one.runId === item.runId && one.type === "run_interrupt_result");
          const time = model.clockTime(item.completedAt ?? run?.completedAt ?? item.createdAt);
          const from = at(run?.startedAt) ?? at(run?.requestedAt);
          const to = at(run?.completedAt);
          const dur = from && to && to > from ? model.took(to - from) : "";
          const stamp = [time, dur].filter(Boolean).join(" · ");
          const intPill = interrupted ? '<span class="interrupted-pill">interrupted</span>' : "";
          const reading = speech.key === row.key;
          const readBtn = hasSpeech
            ? `<button type="button" class="reply-read tap${reading ? " on" : ""}" data-read-msg="${esc(row.key)}" aria-label="${reading ? "Stop reading aloud" : "Read aloud"}">${reading ? '<span class="stop-sq"></span>' : icon("volume-2", 17)}</button>`
            : "";
          // Fork and Reply, as the four buttons under a reply on the desktop (`foot` in rust-ui/src/timeline.rs).
          const forkBtn =
            !this.isSide && !interrupted && run?.completedAt
              ? `<button type="button" class="reply-read tap" data-fork-run="${esc(item.runId)}" aria-label="Fork from this response">${icon("git-fork", 17)}</button>`
              : "";
          const replyBtn =
            !this.isSide && !item.streaming && item.messageId && (item.text ?? "").trim()
              ? `<button type="button" class="reply-read tap" data-reply-msg="${esc(row.key)}" data-reply-id="${esc(item.messageId)}" aria-label="Reply to this response">${icon("reply", 17)}</button>`
              : "";
          footer = `<div class="reply-actions">${intPill}<button type="button" class="reply-copy tap" data-copy-msg="${esc(row.key)}" aria-label="Copy reply">${icon("copy", 16)}</button>${readBtn}${forkBtn}${replyBtn}${stamp ? `<span class="num">${esc(stamp)}</span>` : ""}</div>`;
        }
        // While a reply comes, half-written Markdown waits for its other end, as on the desktop.
        const shown = item.streaming ? settled(item.text ?? "") : item.text;
        return `<div class="ai">${this.markdown(item, shown)}${footer}</div>`;
      }
      case "failure":
        return `<div class="oops">${icon("circle-alert", 18)}<span class="grow">${esc(errorWords(item.failure?.message || item.text || item.message))}</span></div>`;
      case "fold":
        return `<button type="button" class="fold" data-fold="${esc(row.key)}" aria-expanded="${row.open}" style="--accent:${accentOf(open.thread?.modelSelection?.instanceId)}"><span class="fold-ic">${STAR}</span><span class="cut">${esc(row.label)}</span><span class="fold-chev">${icon("chevron-right", 14)}</span></button>`;
      case "group": {
        const [name, words] = model.summary(row.places.map((place) => items[place]));
        return `<button type="button" class="step call" data-fold="${esc(row.key)}" aria-expanded="${row.open}" style="--hue:${HUES[name] ?? HUE_OTHER}"><span class="step-node">${icon(name, 16)}</span><span class="grow cut">${pieces(words, true)}</span><span class="step-chev">${icon("chevron-right", 13)}</span></button>`;
      }
      case "live":
      {
        // The star, a word for what the agent does, and for how long (live_line in rust-ui/src/timeline.rs).
        const since = row.since ?? Date.now();
        const elapsedSec = Math.max(0, Math.floor((Date.now() - since) / 1000));
        const tookText = elapsedSec ? model.took(elapsedSec * 1000) : "0s";
        if (open.request?.())
          return `<div class="live waiting">${STAR}<span class="live-word">Waiting for you</span><span class="live-about">(<span data-took="${since}">${esc(tookText)}</span>)</span></div>`;
        const accent = accentOf(open.thread?.modelSelection?.instanceId);
        const wordText = `${model.word(row.run, elapsedSec)}…`;
        return `<div class="live" style="--accent:${accent}"><span class="live-star" data-star>${STAR}</span><span class="live-word shimmer" data-word="${esc(row.run)}" data-since="${since}" data-text="${esc(wordText)}">${esc(wordText)}</span><span class="live-about">(<span data-took="${since}">${esc(tookText)}</span>${row.thinks ? " · thinking" : ""})</span></div>`;
      }
      case "detail":
        return this.detailHtml(item, row.inset);
      default: {
        if (item.type === "proposed_plan" && item.markdown) {
          return `<div class="ai plan">${this.markdown(item, item.markdown)}</div>`;
        }
        const [name, rawWords] = model.describe(item, root);
        const isOpen = this.opened.has(item.id);
        const runs = model.itemRuns(item) || item.streaming;
        const words = item.type === "reasoning" && isOpen ? (runs ? "Thinking" : "Thought") : rawWords;
        const [begin, ...rest] = words.split(" ");
        let shown = item.type === "file_change" ? `<b>${esc(begin)}</b> ${esc(rest.join(" "))}` : esc(words);
        if (item.type === "user_input_request" && model.answerOf(item)) shown += `<br><b>${esc(model.answerOf(item))}</b>`;
        if (item.type === "run_interrupt_result" && item.message) shown += `<br>${esc(item.message)}`;
        const chev = `<span class="step-chev">${icon("chevron-right", 13)}</span>`;
        // A call has one color from its sign to its last word; other lines are quiet (work_line in timeline.rs).
        const isCall = model.isTool(item) || item.type === "subagent";
        if (isCall) {
          const end = endOf(item);
          const hue = END_COLORS[end] ?? HUES[name] ?? HUE_OTHER;
          const lineText = words.split("\n")[0];
          const textEl = `<span class="grow cut">${pieces(lineText, false, runs)}</span>`;
          return `<button type="button" class="step call${row.inset ? " inset" : ""}${runs ? " running" : ""}" data-fold="${esc(item.id)}" aria-expanded="${isOpen}" style="--hue:${hue}"><span class="step-node">${icon(name, 16)}</span>${textEl}${chev}</button>`;
        }
        const alert = name === "circle-alert";
        const hue = alert ? "#ffb900" : runs ? HUES[name] ?? HUE_OTHER : "";
        const plainFirst = words.split("\n")[0];
        const bodyEl = runs
          ? `<span class="grow few"><span class="shimmer" data-text="${esc(plainFirst)}">${shown}</span></span>`
          : `<span class="grow few">${shown}</span>`;
        const expandable = ["reasoning", "todo_list", "user_input_request", "system_notice", "run_interrupt_result", "notification"].includes(item.type);
        if (!expandable) return `<div class="step"><span class="step-node">${icon(name, 16)}</span>${bodyEl}</div>`;
        return `<button type="button" class="step${row.inset ? " inset" : ""}${alert ? " alert" : ""}${runs ? " running" : ""}" data-fold="${esc(item.id)}" aria-expanded="${isOpen}"${hue ? ` style="--hue:${hue}"` : ""}><span class="step-node${hue ? " lit" : ""}">${icon(name, 16)}</span>${bodyEl}${chev}</button>`;
      }
    }
  }
}

function formatDiffLines(text) {
  return String(text ?? "")
    .split("\n")
    .map((line) => {
      if (line.startsWith("+") && !line.startsWith("+++")) return `<span class="diff-add">${esc(line)}</span>`;
      if (line.startsWith("-") && !line.startsWith("---")) return `<span class="diff-del">${esc(line)}</span>`;
      if (line.startsWith("@@")) return `<span class="diff-hunk">${esc(line)}</span>`;
      return esc(line);
    })
    .join("\n");
}

function errorWords(text) {
  try {
    return JSON.parse(text)?.error?.message ?? text;
  } catch {
    return text || "The agent failed.";
  }
}

/* ---------- Scroll-to-Bottom Pill & Stack Measurement ---------- */

let toBottomHideTimer;
function renderToBottom() {
  const btn = $("to-bottom");
  if (!btn) return;
  const show = !!main && main.showToBottom;
  clearTimeout(toBottomHideTimer);
  if (show) {
    const html = main.hasNewContent
      ? `${icon("arrow-down", 15)}<i class="new-dot"></i><span class="to-label">New reply</span>`
      : icon("arrow-down", 18);
    fill(btn, html);
    btn.hidden = false;
    requestAnimationFrame(() => btn.classList.add("on"));
  } else {
    btn.classList.remove("on");
    toBottomHideTimer = setTimeout(() => {
      if (!btn.classList.contains("on")) btn.hidden = true;
    }, reducedMotion.matches ? 0 : 150);
  }
  measureStack();
}

function measureStack() {
  const stack = $("stack");
  if (!stack) return;
  const h = stack.offsetHeight + 48;
  document.documentElement.style.setProperty("--stack-h", `${Math.max(88, h)}px`);
}

if (typeof ResizeObserver !== "undefined") {
  const ro = new ResizeObserver(measureStack);
  ro.observe($("stack"));
}

/* ---------- Dock Cards (Approvals, Questions, Limits, Queue) ---------- */

// The words of the desktop's approval card (approval_card in rust-ui/src/composer.rs).
const TITLES = {
  command: "Command approval",
  "file-read": "File read approval",
  "file-change": "File change approval",
  "apply-patch": "File change approval",
  "mcp-elicitation": "App access approval",
};

function dock() {
  if (!main) return;
  const { open } = main;
  const request = open.request();
  const isQuestion = request?.kind === "user_input";
  let html = "";
  let summary = "";

  if (isQuestion) {
    html = questionCard(open, request);
  } else if (request) {
    const prompt = open.entryOf(request)?.prompt ?? "";
    const heading = TITLES[request.kind] ?? "App permission approval";
    html = `<div class="dock-card approve collapsible">
      <div class="dock-head"><span style="color:var(--input)">${icon("shield", 16)}</span><h3>${esc(heading)}</h3></div>
      ${prompt ? `<pre>${esc(prompt)}</pre>` : ""}
      <div class="dock-actions">
        <button type="button" class="dock-btn tap" data-decide="decline">Decline</button>
        <button type="button" class="dock-btn primary tap" data-decide="accept">Approve</button>
      </div>
      <button type="button" class="toggle-row" data-do="toggle-always" aria-pressed="${approveAlways}"><span>Always allow this session</span><span class="switch"></span></button>
    </div>`;
    summary = `<button type="button" class="dock-summary tap" data-do="review-dock"><span style="color:var(--input)">${icon("shield-alert", 17)}</span><span class="grow cut">Approval needed</span><span class="act-lbl">Review ${icon("chevron-right", 14)}</span></button>`;
  } else if (open.limit()) {
    html = limitCard(open, open.limit());
    summary = `<button type="button" class="dock-summary tap" data-do="review-dock"><span style="color:var(--u-crit)">${icon("gauge", 17)}</span><span class="grow cut">Usage limit reached</span><span class="act-lbl">Review ${icon("chevron-right", 14)}</span></button>`;
  }

  const queued = open.queued();
  if (queued.length) {
    const rows = queued
      .map(
        (run) =>
          `<div class="queue-row"><span class="q-txt cut">${esc(open.messages.get(run.userMessageId) ?? "Message")}</span><button type="button" class="send-now-pill tap" data-start="${esc(run.id)}">${icon("arrow-up", 13)}Send now</button><button type="button" class="sq" data-cancel="${esc(run.id)}" aria-label="Remove">${icon("x", 16)}</button></div>`,
      )
      .join("");
    const qCard = `<div class="dock-card collapsible"><div class="dock-cap"><span>Queued · <span class="num">${queued.length}</span></span></div>${rows}</div>`;
    html = qCard + html;
    if (!summary) {
      summary = `<button type="button" class="dock-summary tap" data-do="review-dock"><span class="subtle">${icon("clock", 16)}</span><span class="grow cut">${queued.length} queued message${queued.length > 1 ? "s" : ""}</span><span class="act-lbl">View ${icon("chevron-right", 14)}</span></button>`;
    }
  }

  let speechHtml = "";
  if (speech.key && speech.chunks.length) {
    const count = speech.chunks.length;
    const place = count <= 1 ? 100 : (speech.index / (count - 1)) * 100;
    const speed = S.speechRate || 1;
    const rate = `${Number.isInteger(speed) ? speed : speed}×`;
    const playMark = speech.paused
      ? `<svg class="speech-mark play" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5.2c0-1 1.1-1.6 2-1.1l9.2 5.8c.8.5.8 1.7 0 2.2L10 17.9c-.9.5-2-.1-2-1.1z"/></svg>`
      : `<svg class="speech-mark" viewBox="0 0 24 24" aria-hidden="true"><path d="M6.8 5h3.4v14H6.8zm7 0h3.4v14h-3.4z"/></svg>`;
    speechHtml = `<div class="speech-card">
      <div class="speech-line">
        <span class="speech-time num">${speech.index + 1}</span>
        <button type="button" class="speech-track tap" data-do="speech-seek" aria-label="Reading progress">
          <i></i><b style="width:${place}%"></b><s style="left:${place}%"></s>
        </button>
        <span class="speech-time num">${count}</span>
      </div>
      <div class="speech-bar">
        <button type="button" class="speech-rate tap num" data-do="speech-rate" aria-label="Playback speed ${esc(rate)}">${esc(rate)}</button>
        <div class="speech-ctrls">
          <button type="button" class="speech-ic tap" data-do="speech-prev" aria-label="Previous sentence"${speech.index <= 0 ? " disabled" : ""}>${icon("rotate-ccw", 22)}</button>
          <button type="button" class="speech-play tap" data-do="speech-toggle" aria-label="${speech.paused ? "Resume reading" : "Pause reading"}">${playMark}</button>
          <button type="button" class="speech-ic tap" data-do="speech-next" aria-label="Next sentence"${speech.index + 1 >= speech.chunks.length ? " disabled" : ""}>${icon("rotate-cw", 22)}</button>
        </div>
        <button type="button" class="speech-ic tap" data-do="speech-stop" aria-label="Close player">${icon("x", 16)}</button>
      </div>
    </div>`;
  }
  const speechHost = $("speech");
  const speechMoved = speechHost && speechHost.hidden === !!speechHtml;
  fill(speechHost, speechHtml);
  if (speechHost) speechHost.hidden = !speechHtml;

  fill($("dock"), summary + html);
  refresh("mainbox");
  measureStack();
  // The bar sits over the top of the thread. Keep a pinned transcript on the latest line.
  if (speechMoved && main?.stick) {
    const talk = $("talk");
    if (talk) talk.scrollTop = talk.scrollHeight;
  }
}

function questionCard(open, request) {
  const questions = open.questions(request);
  const mine = answers.get(request.id) ?? { number: 0, picked: {}, sent: false };
  answers.set(request.id, mine);
  const question = questions[mine.number];
  if (!question) return "";
  const picked = mine.picked[question.id] ?? [];
  const dots =
    questions.length > 1
      ? `<span class="q-dots">${questions.map((_, i) => `<i class="${i < mine.number ? "done" : i === mine.number ? "now" : ""}"></i>`).join("")}</span>`
      : "";
  const cross = open.canDismiss(request)
    ? `<button type="button" class="sq" style="width:32px;height:32px;margin:-6px -6px -6px 0" data-do="dismiss" aria-label="Dismiss question">${icon("x", 16)}</button>`
    : "";
  const options = (question.options ?? [])
    .map((option, place) => {
      const selected = picked.includes(option.label);
      return `<button type="button" class="opt tap${question.multiSelect ? " multi" : ""}" data-answer="${place}" aria-pressed="${selected}"><i>${selected ? icon("check", 12) : ""}</i><span class="grow"><b>${esc(option.label)}</b>${option.description ? `<span>${esc(option.description)}</span>` : ""}</span></button>`;
    })
    .join("");
  const backBtn = mine.number > 0 ? `<button type="button" class="dock-btn tap" data-do="q-back">Back</button>` : "";
  const nextBtn =
    question.multiSelect || mine.number > 0
      ? `<button type="button" class="dock-btn primary tap" data-do="answered"${picked.length ? "" : " disabled"}>${mine.number + 1 < questions.length ? "Next" : "Send"}</button>`
      : "";
  const footer = backBtn || nextBtn ? `<div class="dock-actions">${backBtn}${nextBtn}</div>` : "";
  const stepLabel = questions.length > 1 ? `Question ${mine.number + 1} of ${questions.length}` : question.header || "Question";
  return `<div class="dock-card question">
    <div class="dock-cap"><span class="grow">${esc(stepLabel)}</span>${dots}${cross}</div>
    <p class="ask-q">${esc(question.question)}</p>
    <div class="ask-opts">${options}</div>
    ${footer}
  </div>`;
}

function limitCard(open, limit) {
  const thread = shell.threads.get(main.id) ?? open.thread;
  const choice = chosen(main.id);
  const resets = at(limit.failure?.resetAt);
  const known = thread?.limitRecovery ?? {};
  const resumes = known.autoResume && known.runId === limit.runId && known.resetAt === limit.failure?.resetAt;
  const passed = resets !== null && resets <= Date.now();
  const spare = spareFor(choice, 100);
  const countdown =
    resets === null
      ? "Reset time unknown"
      : passed
        ? "Limit has reset"
        : `Resets in <time class="num" data-left="${resets}"></time>`;
  const note = resumes && !passed ? "Will continue automatically at reset." : spare ? `${titleOf(spare.instanceId)[0]} has capacity.` : "";
  const buttons = [];
  if (passed || resets === null) {
    buttons.push(`<button type="button" class="dock-btn primary tap" data-do="goon">Resume now</button>`);
  } else {
    buttons.push(`<button type="button" class="dock-btn tap" data-do="goon">Resume now</button>`);
    buttons.push(`<button type="button" class="dock-btn primary tap" data-do="resume">${resumes ? "Cancel auto-resume" : "Go on at reset"}</button>`);
  }
  const otherBtn = spare
    ? `<button type="button" class="dock-link tap" data-do="switch">Use ${esc(titleOf(spare.instanceId)[0])}</button>`
    : `<button type="button" class="dock-link tap" data-model="mainbox">Use another account</button>`;
  return `<div class="dock-card collapsible">
    <div class="dock-head"><span style="color:var(--u-crit)">${icon("gauge", 18)}</span><h3>Usage limit reached</h3></div>
    <div class="dock-countdown">${countdown}</div>
    ${note ? `<p class="desc">${esc(note)}</p>` : ""}
    <div class="dock-actions">${buttons.join("")}</div>
    ${otherBtn}
  </div>`;
}

/* ---------- Message Boxes, Photos & Slash Popover ---------- */

const boxes = {
  mainbox: () => ({ key: boxKey(), thread: S.open, talk: main }),
  sidebox: () => ({ key: btwDraftKey(S.open), thread: btwOf(S.open).sideId, talk: side }),
  newbox: () => ({ key: "new", thread: undefined, talk: undefined }),
};

function boxKey() {
  const request = main?.open.request();
  return request?.kind === "user_input" ? `answer:${request.id}` : S.open;
}

const modelKey = (place) => ({ mainbox: S.open, sidebox: btwOf(S.open).sideId ?? btwDraftKey(S.open), newbox: "new" })[place];

const draftPhotos = new Map();
const PHOTO_LIMIT = 10 * 1024 * 1024;
/** Any non-image file (video, PDF, audio, text, etc.) goes up to 2 GB, matching `MAX_FILE` in `rust/src/attachments.rs`. */
const FILE_LIMIT = 2 * 1024 * 1024 * 1024;
const isImageFile = (file) =>
  file.type.startsWith("image/") || /\.(heic|heif|avif|jpe?g|png|webp|gif|bmp)$/i.test(file.name);
const isVideo = (file) => file.type.startsWith("video/") || /\.(mov|mp4|m4v|webm|3gp|mkv|avi|ogv)$/i.test(file.name);
const FILE_MIMES = {
  mov: "video/quicktime",
  mp4: "video/mp4",
  m4v: "video/x-m4v",
  webm: "video/webm",
  "3gp": "video/3gpp",
  mkv: "video/x-matroska",
  avi: "video/x-msvideo",
  pdf: "application/pdf",
  json: "application/json",
  zip: "application/zip",
  csv: "text/csv",
  html: "text/html",
  htm: "text/html",
  md: "text/markdown",
  txt: "text/plain",
  log: "text/plain",
};
const photoTypes = new Set(["image/gif", "image/jpeg", "image/png", "image/webp"]);

function photosChanged(key) {
  for (const place of Object.keys(boxes)) {
    if ($(place)?.querySelector("textarea")?.dataset.key === key) refresh(place);
  }
  if (S.open && key === btwDraftKey(S.open)) renderBtwChrome();
}

function addPhotos(place, files) {
  if (place === "mainbox" && main?.open.request()) return false;
  const picked = [...files].filter(Boolean);
  if (!picked.length) return false;
  const { key } = boxes[place]();
  const photos = draftPhotos.get(key) ?? [];
  draftPhotos.set(key, photos);
  for (const file of picked) {
    if (photos.length >= 100) {
      toast("A message can have up to 100 attachments.");
      break;
    }
    if (file.size === 0) {
      toast(`${file.name || "This file"} is empty, so it cannot be attached.`);
      continue;
    }
    if (file.size > FILE_LIMIT) {
      toast(`${file.name || "This file"} is larger than 2 GB, so it cannot be attached.`);
      continue;
    }
    const kind = isImageFile(file) ? "image" : isVideo(file) ? "video" : "file";
    const url = kind === "file" ? "" : URL.createObjectURL(file);
    const photo = { key: uuid(), file, url, kind, video: kind === "video" };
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
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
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
  photo.error = "";
  photosChanged(key);
  try {
    let file = photo.file;
    let asImage = photo.kind === "image";
    if (asImage) {
      try {
        file = await photoBody(photo);
      } catch (convertError) {
        // Formats the browser cannot decode (e.g. HEIC/RAW/TIFF) or oversized photos fall back to `type: "file"`.
        if (photo.file.size <= FILE_LIMIT && !photoTypes.has(photo.file.type)) {
          asImage = false;
          photo.kind = "file";
          file = photo.file;
        } else {
          throw convertError;
        }
      }
    }
    if (!present()) return;
    const ending = file.name.split(".").pop()?.toLowerCase() ?? "";
    const info = asImage
      ? { type: "image", name: (file.name.trim() || "Photo").slice(0, 255), mimeType: file.type, sizeBytes: file.size }
      : {
          type: "file",
          name: (file.name.trim() || (photo.video ? "Video.mov" : "File")).slice(0, 255),
          mimeType: file.type || FILE_MIMES[ending] || "application/octet-stream",
          sizeBytes: file.size,
        };
    const { attachmentId, relativeUrl } = await net.ask("attachments.createUploadUrl", info);
    if (!present()) return;
    const sent = await fetch(relativeUrl, { method: "POST", body: file });
    if (!sent.ok) throw Error(`Upload failed (${sent.status}).`);
    if (!present()) return deleteUpload(attachmentId);
    photo.attachment = { ...info, id: attachmentId };
    photo.state = "ready";
  } catch (error) {
    photo.state = "failed";
    photo.error = error?.message || "Upload failed.";
    if (present()) toast(`Could not attach ${photo.file?.name || "file"}. ${photo.error}`);
  }
  if (present()) photosChanged(key);
}

function showPhotos(element, photos) {
  const strip = element.querySelector(".draft-photos");
  fill(
    strip,
    photos
      .map((photo) => {
        const veil =
          photo.state === "uploading"
            ? '<span class="ph-veil" role="status" aria-label="Uploading"><i class="ph-spin"></i></span>'
            : photo.state === "failed"
              ? `<button type="button" class="ph-veil" data-retry-photo="${photo.key}" aria-label="Retry upload" title="${esc(photo.error || "Retry upload")}">${icon("refresh-cw", 18)}</button>`
              : "";
        if (photo.kind === "file") {
          const fname = photo.file?.name || "File";
          return `<div class="draft-photo draft-file${photo.state === "failed" ? " failed" : ""}" title="${esc(photo.error || fname)}">${icon(fileIconFor(fname, photo.file?.type), 18)}<span class="df-meta"><b class="cut">${esc(fname)}</b><small>${esc(photo.state === "failed" ? photo.error || "Failed" : sizeName(photo.file?.size))}</small></span>${veil}<button type="button" class="ph-rm tap" data-remove-photo="${photo.key}" aria-label="Remove file">${icon("x", 12)}</button></div>`;
        }
        const view = photo.video
          ? `<video src="${esc(photo.url)}#t=0.1" muted playsinline preload="metadata"></video><span class="ph-video">${icon("play", 12)}</span>`
          : `<button type="button" class="draft-img-tap" data-preview-img="${esc(photo.url)}" data-preview-name="${esc(photo.file?.name || "Photo")}"><img src="${esc(photo.url)}" alt=""></button>`;
        return `<div class="draft-photo${photo.state === "failed" ? " failed" : ""}">${view}${veil}<button type="button" class="ph-rm tap" data-remove-photo="${photo.key}" aria-label="Remove attachment">${icon("x", 12)}</button></div>`;
      })
      .join(""),
  );
}

function placeEffort(card) {
  const button = card.previousElementSibling.getBoundingClientRect();
  const width = Math.min(innerWidth - 24, 302);
  card.style.left = `${Math.max(12, Math.min(innerWidth - width - 12, button.right - width))}px`;
  card.style.top = `${Math.max(8, button.top - 98)}px`;
}

function effortControls(place, choice) {
  const button = $(place).querySelector(".effort-pill");
  const card = button.nextElementSibling;
  const option = choice && effortOf(choice);
  const levels = (option?.options ?? []).filter((level) => !option.promptInjectedValues?.includes(level.id));
  button.hidden = levels.length < 2;
  if (button.hidden) {
    if (card.matches(":popover-open")) card.hidePopover();
    return;
  }
  const value = effortValue(choice, option) ?? option.currentValue;
  const index = Math.max(0, levels.findIndex((level) => level.id === value));
  const label = levels[index].label ?? levels[index].id;
  const last = levels.length - 1;
  fill(button, `<span class="cut">${esc(label)}</span>${icon("chevron-down", 14)}`);
  button.setAttribute("aria-label", `Choose effort (${label})`);
  const input = card.querySelector("input");
  input.max = last;
  input.value = index;
  input.setAttribute("aria-valuetext", label);
  card.querySelector("strong").textContent = label;
  const track = card.querySelector(".effort-track");
  track.style.setProperty("--level", index / last);
  fill(track, `<b></b>` + levels.map((_, i) => `<i style="left:${100 * i / last}%"></i>`).join(""));
  input.oninput = () => {
    const key = modelKey(place);
    const now = chosen(key);
    if (!now || now.model !== choice.model || now.instanceId !== choice.instanceId) return;
    const others = (now.options ?? []).filter((one) => one.id !== option.id);
    const next = { id: option.id, value: levels[input.valueAsNumber].id };
    S.models[key] = { ...now, model: entryOf(now).slug, options: [...others, next] };
    keep();
    refresh(place);
  };
}

function box(place, hint) {
  $(place).innerHTML = `<div class="slash" aria-label="Slash commands" hidden></div><div class="chips"></div><div class="draft-photos"></div><textarea rows="1" aria-label="Message" enterkeyhint="enter" autocomplete="off" placeholder="${esc(hint)}"></textarea><div class="tools"><input type="file" multiple hidden><button type="button" class="attach-btn tap" data-photos="${place}" aria-label="Attach files">${icon("paperclip", 18)}</button><button type="button" class="model-pill tap" data-model="${place}"></button><button type="button" class="effort-pill tap" popovertarget="effort-${place}" hidden></button><div class="effort-card" id="effort-${place}" popover><strong></strong><div class="effort-track" aria-hidden="true"></div><input type="range" min="0" step="1" aria-label="Effort"></div><button type="button" class="send tap" data-send="${place}" aria-label="Send"></button></div>`;
  const text = $(place).querySelector("textarea");
  const card = $(place).querySelector(".effort-card");
  // Cancelling mousedown to keep the keyboard also cancels native range selection.
  const slider = card.querySelector("input");
  slider.onpointerdown = (event) => {
    if (event.pointerType !== "touch" || !event.isPrimary || document.activeElement !== text) return;
    event.preventDefault();
    slider.setPointerCapture(event.pointerId);
    const track = card.querySelector(".effort-track");
    const select = (move) => {
      if (move.pointerId !== event.pointerId) return;
      const { left, width } = track.getBoundingClientRect();
      const previous = slider.value;
      slider.valueAsNumber = Math.round(((move.clientX - left) / width) * slider.max);
      if (slider.value !== previous) slider.dispatchEvent(new Event("input", { bubbles: true }));
    };
    select(event);
    slider.onpointermove = select;
    slider.onlostpointercapture = () => {
      slider.onpointermove = null;
    };
  };
  card.onclick = (event) => {
    if (event.target !== card) return;
    const { left, right, top, bottom } = card.getBoundingClientRect();
    if (event.clientX < left || event.clientX > right || event.clientY < top || event.clientY > bottom) {
      card.hidePopover();
    }
  };
  card.onbeforetoggle = (event) => {
    if (event.newState === "open") placeEffort(card);
  };
  card.onkeydown = (event) => {
    event.stopPropagation();
    if (event.key === "Enter") card.hidePopover();
  };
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
    if (place === "sidebox" && S.open) renderBtwChrome();
  };
  refresh(place);
}

const OWN_SLASH = {
  btw: "Ask a side question without leaving",
  side: "Ask a side question",
  model: "Switch account or model",
  fork: "Fork from the last response",
  idea: "Open Ideas checklist",
};

function hideSlash(menu) {
  if (menu.hidden && !menu.classList.contains("on")) return;
  menu.classList.remove("on");
  clearTimeout(menu._hideTimer);
  menu._hideTimer = setTimeout(() => {
    if (!menu.classList.contains("on")) menu.hidden = true;
  }, reducedMotion.matches ? 0 : 110);
}

function slashMenu(place, element, text, choice, request) {
  const menu = element.querySelector(".slash");
  const prefix = /^\/([\w-]*)$/.exec(text)?.[1]?.toLowerCase();
  if (request || prefix === undefined) {
    hideSlash(menu);
    return;
  }
  const commands = new Map();
  for (const [name, description] of Object.entries(OWN_SLASH)) {
    if (place === "mainbox" || name === "model" || name === "idea") commands.set(name, description);
  }
  for (const { name, description } of provider(choice?.instanceId)?.slashCommands ?? []) {
    if (/^[\w-]+$/.test(name) && !commands.has(name)) commands.set(name, description);
  }
  const matches = [...commands].filter(([name]) => name.toLowerCase().startsWith(prefix));
  if (!matches.length) {
    hideSlash(menu);
    return;
  }
  fill(
    menu,
    matches
      .map(
        ([name, description]) =>
          `<button type="button" data-slash="${esc(name)}"><b>/${esc(name)}</b><span class="cut">${esc(description ?? "")}</span></button>`,
      )
      .join(""),
  );
  clearTimeout(menu._hideTimer);
  if (menu.hidden) {
    menu.hidden = false;
    void menu.offsetWidth;
  }
  menu.classList.add("on");
}

function size(text) {
  text.style.height = "auto";
  text.style.height = `${text.scrollHeight}px`;
  measureStack();
}

const isBusy = (talk) => !!talk?.open.liveRun() || (!!talk?.id && model.isRunning(shell.threads.get(talk.id) ?? {}));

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
  if (place === "mainbox") {
    text.placeholder = !request ? "Ask anything…" : request.kind === "user_input" ? "Or type your own answer…" : "Tell it what to do instead…";
  }
  const chip = place === "mainbox" && S.chips[S.open];
  const photos = request ? [] : (draftPhotos.get(key) ?? []);
  showPhotos(element, photos);
  element.querySelector("[data-photos]").hidden = !!request;
  fill(
    element.querySelector(".chips"),
    chip
      ? `<span class="tag">${icon(chip.reply ? "reply" : "corner-down-left", 13)}<span class="cut">${chip.reply ? "Replying to " : ""}${esc(chip.label)}</span><button type="button" class="tag-x tap" data-do="unchip" aria-label="${chip.reply ? "Cancel reply" : "Remove Btw context"}">${icon("x", 13)}</button></span>`
      : "",
  );

  // Independent model and effort controls.
  const choice = chosen(modelKey(place));
  slashMenu(place, element, text.value, choice, request);
  const name = modelName(choice);
  effortControls(place, choice);
  fill(
    element.querySelector(".model-pill"),
    `${logo(choice?.instanceId, 16)}<span class="cut">${esc(name)}</span>`,
  );
  if (place === "mainbox") keepLimits(choice?.instanceId);

  const full = !!text.value.trim() || !!(chip && !chip.reply) || photos.length > 0;
  const does = full || !talk || request ? "send" : isBusy(talk) ? "stop" : talk.open.canGoOn() && !talk.open.limit() ? "play" : "send";
  const button = element.querySelector(".send");
  const changedAction = button.dataset.does && button.dataset.does !== does;
  button.dataset.does = does;
  button.classList.toggle("idle", does === "send" && !full);
  button.setAttribute("aria-label", { send: "Send", stop: "Stop", play: "Go on" }[does]);
  // The signs of the desktop's round button (composer.rs): arrow-up at 20 with lines of 2.4, and a filled white
  // "play" at 16 whose corners are parts of circles of 3.
  const signs = {
    send: icon("arrow-up", 20).replace('<svg class="i"', '<svg class="i arrow"'),
    stop: '<span class="stop"></span>',
    play: '<svg class="i" style="--s:16px" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 5 19 12 7 19Z" fill="currentColor" stroke="currentColor" stroke-width="6" stroke-linejoin="round"/></svg>',
  };
  fill(button, signs[does]);
  if (changedAction && !reducedMotion.matches) {
    button.animate({ scale: [0.8, 1], opacity: [0.5, 1] }, { duration: 120, easing: "cubic-bezier(0.22,1,0.36,1)" });
  }
}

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
      for (const photo of photos) if (photo.url) URL.revokeObjectURL(photo.url);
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

/** The text of a reply as a person reads it: without the signs of Markdown, with single spaces. */
function plainWords(text) {
  return String(text ?? "")
    .slice(0, 900)
    .replace(/```[^\n]*\n?/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s{0,3}(#{1,6}|>|[-*+]|\d+[.)])\s+/gm, "")
    .replace(/[*_`~]+/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** The part of a text within `most` UTF-16 units, without cutting a letter in two. */
function within(text, most) {
  let part = text.slice(0, most);
  if (/[\ud800-\udbff]$/.test(part)) part = part.slice(0, -1);
  return part;
}

/** The short id of the response, as `context_id` in rust-ui/src/replies.rs, so both make the same reference. */
function replyContextId(message) {
  const id = `response_${message}`;
  if (/^[A-Za-z0-9_-]+$/.test(id) && id.length <= 128) return id;
  let forward = 0x811c9dc5;
  let back = 0x9dc5811c;
  for (let i = 0; i < id.length; i++) {
    forward = Math.imul(forward ^ id.charCodeAt(i), 0x01000193) >>> 0;
    back = Math.imul(back ^ id.charCodeAt(id.length - 1 - i), 0x01000193) >>> 0;
  }
  const slug = id.split(/[^A-Za-z0-9_-]+/).filter(Boolean).join("-").replace(/^-+|-+$/g, "").slice(0, 48);
  const hex = (n) => n.toString(16).padStart(8, "0");
  return `${slug}-${hex(forward)}${hex(back)}`;
}

/** What the server needs to know about the response that a message answers, as `record` in rust-ui/src/replies.rs. */
function replyRecord(environment, thread, message, text) {
  const words = plainWords(text);
  const opening = within(words, 300).trimEnd();
  const rest = words.slice(opening.length);
  const label = within(opening, 64).replace(/[[\]\\]/g, " ").split(/\s+/).filter(Boolean).join(" ");
  return {
    version: 1,
    kind: "response",
    contextId: replyContextId(message),
    label,
    citation: {
      version: 1,
      environmentId: environment,
      threadId: thread,
      messageId: message,
      text: opening,
      start: 0,
      end: opening.length,
      prefix: "",
      suffix: within(rest, 32),
    },
  };
}

async function dispatch(talk, thread, words, choice, taken, previewId) {
  const id = previewId ?? uuid();
  const reply = taken?.chip?.reply;
  const label = taken?.chip?.label.replace(/[[\]\\]/g, " ").split(/\s+/).join(" ").trim();
  const context = taken?.chip && !reply && `thread_${taken.chip.id}`;
  // A reply to one response puts its link in front, as `with_reference` in rust-ui/src/replies.rs.
  const text = reply
    ? `[${reply.label}](t3-context://v1/response/${reply.contextId}) ${words}`
    : context
      ? `${words ? `${words} ` : ""}[${label}](t3-context://v1/thread/${context})`
      : words;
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
  if (reply) payload.context = { version: 1, records: [reply] };
  if (context) {
    payload.context = {
      version: 1,
      records: [
        { version: 1, kind: "thread", contextId: context, label, title: label, environmentId: config.environment, threadId: taken.chip.id },
      ],
    };
  }
  if (!previewId) talk.sends.set(id, null);
  talk.pending.push({ id, text });
  talk.stick = true;
  talk.changed();
  try {
    await net.ask("orchestration.dispatchCommand", payload);
    delete S.models[thread];
    keep();
  } catch (error) {
    talk.sends.delete(id);
    talk.pending = talk.pending.filter((one) => one.id !== id);
    talk.changed();
    throw error;
  }
}

function photoProblem(photos) {
  if (photos.some((photo) => photo.state === "uploading")) return "Wait for attachments to finish uploading.";
  if (photos.some((photo) => photo.state === "failed")) return "Retry or remove failed attachments.";
  const imageBytes = photos
    .filter((photo) => photo.attachment?.type === "image")
    .reduce((sum, photo) => sum + (photo.attachment?.sizeBytes ?? 0), 0);
  if (imageBytes > 8 * PHOTO_LIMIT) return "Photos in one message can total up to 80 MB.";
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
  if (!request && words === "/idea") {
    delete S.drafts[key];
    redraw(place);
    return DO.ideas();
  }
  const btwCmd = !request && place === "mainbox" && /^\/(btw|side)(\s|$)/.test(words);
  const photos = request || btwCmd ? [] : (draftPhotos.get(key) ?? []);
  if (!words && (!chip || chip.reply) && !photos.length) return;
  if (!net.connected) return toast("Not connected. Your text is still here.");
  if (talk?.id && !talk.open.loaded) return toast("Chat is still loading. Your text is still here.");
  if (!request && place === "mainbox" && words === "/fork") return forkFromPhone(talk, key);
  if (place === "sidebox") return askSide();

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

  if (btwCmd) {
    const question = words.replace(/^\/\w+\s*/, "").trim();
    delete S.drafts[key];
    redraw(place);
    if (!question) {
      openBtw(true);
      return;
    }
    // ChatGPT-style `/btw <question>`: send in background and stay in main chat with collapsed pill!
    await sendBtwQuick(S.open, question);
    return;
  }

  if (place === "mainbox") followDismissal();
  const taken = take(place, !request);
  try {
    if (request) {
      await command("The answer did not reach the agent", { ...respond(request), decision: "decline", feedback: words });
    } else {
      await dispatch(talk, thread, words, chosen(thread), taken);
    }
    taken.done();
  } catch (error) {
    taken.back();
    if (!request) toast(`Message not sent. ${error.message}`);
  }
}

const forking = new Set();
async function forkFromPhone(talk, key, runId) {
  if (!talk || forking.has(key)) return;
  const run = runId ? talk.open.runs.get(runId) : talk.open.newest((r) => !!r.completedAt);
  if (!run) return toast("No finished response to fork from yet.");
  const target = uuid();
  forking.add(key);
  try {
    await command("Could not fork chat", {
      type: "thread.fork",
      createdBy: "user",
      creationSource: "web",
      sourceThreadId: talk.id,
      targetThreadId: target,
      sourcePoint: { type: "run", runId: run.id },
    });
    if (S.drafts[key]?.trim() === "/fork") delete S.drafts[key];
    keep();
    if (S.open === talk.id) {
      replaceThread(target);
      toast("Forked chat");
    }
  } finally {
    forking.delete(key);
  }
}

const respond = (request) => ({ type: "runtime-request.respond", threadId: S.open, requestId: request.id });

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
  const messageId = uuid();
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
      initialMessage: { messageId, text: taken.text, attachments: taken.attachments },
    });
    taken.done();
    delete S.models.new;
    keep();
    if (!shell.threads.has(threadId)) shell.threads.set(threadId, { id: threadId, projectId: project, title, modelSelection: choice });
    if (!S.open && !kind) {
      S.tab = "working";
      openThread(threadId);
      main.sends.set(messageId, null);
    }
  } catch (error) {
    taken.back();
    toast(`Could not start chat. ${error.message}`);
  }
}

/* ---------- Thread View & Navigation ---------- */

const title = (id) => shell.threads.get(id)?.title || main?.open.thread?.title || "New thread";

function thead() {
  if (!S.open) return;
  syncAppGroup();
  const thread = shell.threads.get(S.open) ?? main?.open.thread;
  const project = thread?.projectId;
  colorHeader($("thead"), project);
  const prov = providerShortName(thread?.modelSelection?.instanceId);
  const st = thread ? model.status(thread) : "";
  const since = at(thread?.activityRunStartedAt) ?? at(thread?.latestRunStartedAt);
  let subStatus = "";
  if (st === "working" || st === "preparing") {
    subStatus = ` · <span class="st-live">Running <time class="num" data-clock="${since ?? Date.now()}"></time></span>`;
  } else if (["approval", "input", "action", "request", "asks", "unfinished", "limited", "stopped", "failed"].includes(st)) {
    subStatus = ` · <span class="st-input">Needs input</span>`;
  }

  const account = chosen(S.open)?.instanceId ?? thread?.modelSelection?.instanceId;

  fill(
    $("thead"),
    `<button type="button" class="icon-btn plain tap" data-do="back" aria-label="Back to list" style="color:var(--t1)">${icon("chevron-left", 24)}</button>
    <button type="button" class="thead-title" data-do="rename-open" aria-label="Rename chat">
      <b class="cut">${esc(title(S.open))}</b>
      <small>${badge(project, 14)}<span class="cut">${esc(nameOf(project))}${prov ? ` · ${esc(prov)}` : ""}</span>${connDot()}${subStatus}</small>
    </button>
    ${account ? usageButton(account) : ""}`,
  );
}

function show(id) {
  const left = S.open;
  if (left && !id && !keepingChat) {
    for (const group of Object.keys(keptChats)) if (keptChats[group] === left) delete keptChats[group];
  }
  keepingChat = false;
  main?.close();
  teardownSide();
  if (!id) limitsSeen = undefined;
  S.open = id;
  watched = undefined;
  approveAlways = false;
  if (id) {
    S.last = id;
    void clearThreadNotice(id);
    main = new Talk(id, $("talk"), dock, false);
    fill($("dock"), "");
    box("mainbox", "Ask anything…");
    restoreBtwForThread(id);
    thead();
    renderToBottom();
    measureStack();
  } else {
    main = undefined;
    $("btw-pill").hidden = true;
    $("to-bottom").classList.remove("on");
    $("to-bottom").hidden = true;
  }
  $("app").classList.toggle("pushed", !!id);
  $("app").classList.remove("btw-open");
  $("thread").inert = !id;
  $("home").inert = !!id;
  syncAppGroup();
  keep();
  home();
}

function openThread(id) {
  if (!id) return;
  history.pushState({ thread: id }, "");
  show(id);
}

function replaceThread(id) {
  history.replaceState({ thread: id }, "");
  show(id);
}

/** Set while a swipe back waits for its history step: the swipe has already slid the chat away. */
let swipeSettle;

addEventListener("popstate", ({ state: place, hasUAVisualTransition }) => {
  document.activeElement?.blur();
  const settle = swipeSettle;
  swipeSettle = undefined;
  if (hasUAVisualTransition || settle) {
    $("app").classList.add("still");
    if (!settle) setTimeout(() => $("app").classList.remove("still"), 120);
  }
  if (isLightboxOpen()) closeLightbox();
  if (isDialogOpen()) closeDialog(null);
  closeSheet();
  if (isBtwOpen()) collapseBtw(true);
  if (place?.ideas) DO.ideas();
  else {
    hideIdeas();
    show(place?.thread);
  }
  settle?.();
});

const back = () => {
  if (history.state?.thread || history.state?.ideas) history.back();
  else show(undefined);
};

/** The end of a swipe back: the screen changes at once, with no second slide. */
const swipeBack = (settle) => {
  if (history.state?.thread || history.state?.ideas) {
    swipeSettle = settle;
    history.back();
    // Should the history step never come, the chat is still put back where its classes say.
    setTimeout(() => {
      if (swipeSettle !== settle) return;
      swipeSettle = undefined;
      settle();
    }, 700);
  } else {
    $("app").classList.add("still");
    show(undefined);
    settle();
  }
};

/* ---------- ChatGPT-Style Collapsible Btw Side Chat ---------- */

function teardownSide() {
  side?.close();
  side = undefined;
  const sheetEl = $("btw");
  sheetEl.classList.remove("on", "drag");
  sheetEl.inert = true;
  sheetEl.style.transform = "";
  $("app").classList.remove("btw-open");
  if (!kind) $("scrim").classList.remove("on");
}

function restoreBtwForThread(parentId) {
  const st = btwOf(parentId);
  const serverSide = shell.sideOf(parentId);
  if (serverSide && !st.dismissed) {
    st.sideId = serverSide.id;
  } else if (!serverSide && st.sideId && shell.loaded) {
    st.sideId = undefined;
  }
  const hasDraft = !!(S.drafts[btwDraftKey(parentId)] ?? "").trim() || (draftPhotos.get(btwDraftKey(parentId))?.length ?? 0) > 0;
  if (st.sideId || hasDraft) {
    st.dismissed = false;
    st.mode = "collapsed";
    ensureSideMounted(parentId);
  } else {
    st.mode = "none";
  }
  renderBtwChrome();
}

function ensureSideMounted(parentId) {
  const st = btwOf(parentId);
  if (side && side._parentId === parentId && side.id === st.sideId) return;
  drawSideSheet(parentId);
}

function drawSideSheet(parentId) {
  const st = btwOf(parentId);
  const sheetEl = $("btw");
  sheetEl.innerHTML = `<button type="button" class="grip" aria-label="Collapse Btw"><span class="bar-pill"></span></button>
    <header>
      <button type="button" class="icon-btn plain tap" data-do="btw-collapse" aria-label="Collapse Btw">${icon("chevron-down", 22)}</button>
      <div class="btw-title-col">
        <span class="btw-title-line"><i class="btw-dot"></i><span>Btw</span></span>
        <span class="btw-sub" id="btw-sub">Side chat</span>
      </div>
      <button type="button" class="icon-btn plain tap" data-do="btw-new" aria-label="New Btw chat">${icon("square-pen", 18)}</button>
      <button type="button" class="icon-btn plain btw-close-btn tap" data-do="btw-close-sheet" aria-label="Close Btw completely">${icon("x", 20)}</button>
    </header>
    <div class="btw-context">
      ${icon("corner-down-right", 14)}
      <span class="grow cut">From <strong>${esc(title(parentId))}</strong></span>
      <button type="button" class="add-chat-pill tap" id="btw-add-btn" data-do="btw-add" hidden>${icon("corner-down-left", 13)}Add to chat</button>
    </div>
    <div class="talk" id="sidetalk"></div>
    <div id="sidefoot"><div class="box" id="sidebox"></div></div>`;
  side?.close();
  side = new Talk(st.sideId, $("sidetalk"), () => syncBtwState(parentId), true);
  side._parentId = parentId;
  box("sidebox", "Ask on the side…");
  attachSheetDrag({
    sheet: sheetEl,
    scrim: $("scrim"),
    thread: $("thread"),
    baseScrim: 0.52,
    scaleThread: true,
    onDismiss: () => collapseBtw(),
    reducedMotion,
  });
  syncBtwState(parentId);
}

function syncBtwState(parentId) {
  if (!parentId || parentId !== S.open) return;
  const st = btwOf(parentId);
  const serverThread = st.sideId ? shell.threads.get(st.sideId) : undefined;
  const prevStatus = st.status;
  st.status = model.deriveBtwStatus(serverThread, side?.open);
  st.messageCount = model.messageCount(side?.open);
  const lastText = model.lastAssistantText(side?.open);
  st.snippet = plainSnippet(lastText, 64);

  let justFinished = false;
  if (prevStatus === "working" && st.status === "ready" && st.mode !== "open") {
    st.unseen = true;
    justFinished = true;
  }

  // Update open sheet header + Add to chat button
  const sub = $("btw-sub");
  if (sub) {
    sub.classList.toggle("working", st.status === "working");
    sub.textContent =
      st.status === "working"
        ? "Thinking…"
        : st.messageCount > 0
          ? `${st.messageCount} message${st.messageCount === 1 ? "" : "s"}`
          : "Side chat";
  }
  const addBtn = $("btw-add-btn");
  if (addBtn) addBtn.hidden = !(st.sideId && st.messageCount > 0);
  refresh("sidebox");
  renderBtwChrome(justFinished);
}

function renderBtwChrome(hop = false) {
  if (!S.open) return;
  const st = btwOf(S.open);
  const pill = $("btw-pill");
  const showPill = st.mode === "collapsed" && !isBtwEmpty(S.open);
  pill.hidden = !showPill;
  if (showPill) {
    const draft = (S.drafts[btwDraftKey(S.open)] ?? "").trim();
    let statusText = "Side chat";
    if (st.status === "working") statusText = "Thinking…";
    else if (st.unseen) statusText = "Reply ready";
    else if (st.snippet) statusText = st.snippet;
    else if (draft) statusText = `Draft · ${plainSnippet(draft, 36)}`;
    else if (st.status === "error") statusText = "Stopped";

    pill.dataset.status = st.status;
    pill.classList.toggle("unseen", st.unseen);
    fill(
      pill,
      `<button type="button" class="pill-main tap" data-do="btw-expand" aria-label="Open Btw chat"><span class="ic">${icon("messages-square", 15)}</span><span class="pill-text"><span class="lbl">Btw</span><span class="st" aria-live="polite">· ${esc(statusText)}</span></span></button><button type="button" class="pill-x tap" data-do="btw-close-pill" aria-label="Close Btw chat">${icon("x", 15)}</button>`,
    );
    if (hop && !reducedMotion.matches) {
      pill.classList.remove("hop");
      void pill.offsetWidth;
      pill.classList.add("hop");
    }
  }
  measureStack();
}

function openBtw(shouldFocus = false) {
  if (!S.open) return;
  if (kind) closeSheet();
  const parentId = S.open;
  const st = btwOf(parentId);
  st.dismissed = false;
  st.unseen = false;
  ensureSideMounted(parentId);
  st.mode = "open";
  const sheetEl = $("btw");
  sheetEl.classList.remove("drag");
  sheetEl.style.transform = "";
  sheetEl.inert = false;
  $("scrim").classList.add("on");
  $("app").classList.add("btw-open");
  requestAnimationFrame(() => {
    sheetEl.classList.add("on");
    if (shouldFocus || isBtwEmpty(parentId)) {
      $("sidebox")?.querySelector("textarea")?.focus({ preventScroll: true });
    }
  });
  renderBtwChrome();
}

function collapseBtw(silent = false) {
  if (!S.open) return;
  const parentId = S.open;
  const st = btwOf(parentId);
  document.activeElement?.blur();
  const sheetEl = $("btw");
  sheetEl.classList.remove("on", "drag");
  sheetEl.inert = true;
  sheetEl.style.transform = "";
  $("app").classList.remove("btw-open");
  if (!kind) $("scrim").classList.remove("on");

  if (isBtwEmpty(parentId)) {
    st.mode = "none";
    side?.close();
    side = undefined;
  } else {
    st.mode = "collapsed";
    // Keep `side` subscribed in background so live working/reply-ready updates the pill in real time!
  }
  if (!silent) renderBtwChrome();
}

async function requestCloseBtw(from) {
  if (!S.open) return;
  const parentId = S.open;
  const st = btwOf(parentId);
  if (isBtwEmpty(parentId)) {
    st.mode = "none";
    teardownSide();
    renderBtwChrome();
    return;
  }
  const hasThread = !!st.sideId;
  const draft = (S.drafts[btwDraftKey(parentId)] ?? "").trim();
  const photoCount = draftPhotos.get(btwDraftKey(parentId))?.length ?? 0;
  const offlineBlocked = hasThread && !net.connected;

  let titleText = "Close Btw chat?";
  let bodyText = "";
  let dangerLabel = "Close completely";
  let iconName = "trash-2";
  let tone = "danger";

  if (hasThread) {
    const n = st.messageCount;
    const msgPart = n > 0 ? ` (${n} message${n === 1 ? "" : "s"})` : "";
    const draftPart = draft ? " and its unsent draft" : "";
    bodyText = `Closing completely will permanently delete this side chat${msgPart}${draftPart}. You can collapse it instead to keep it handy, or add it to the main chat first.`;
    if (st.status === "working") bodyText += " It is still working; closing stops it.";
    if (offlineBlocked) bodyText += " Reconnect to delete it.";
  } else {
    titleText = "Discard Btw draft?";
    iconName = "triangle-alert";
    tone = "warn";
    dangerLabel = "Discard";
    const photoPart = photoCount > 0 ? ` and ${photoCount} photo${photoCount === 1 ? "" : "s"}` : "";
    bodyText = `Your unsent message${photoPart} will be lost. Collapse instead to keep it handy.`;
  }

  const actions = [{ label: dangerLabel, kind: "danger", value: "close", disabled: offlineBlocked }];
  if (from === "sheet") actions.push({ label: "Collapse instead", kind: "secondary", value: "collapse" });
  actions.push({ label: "Cancel", kind: "ghost", value: "cancel" });

  const choice = await confirmDialog({
    iconSvg: icon(iconName, 24),
    tone,
    title: titleText,
    body: bodyText,
    actions,
  });

  if (choice === "collapse") return collapseBtw();
  if (choice !== "close") return;
  await closeBtwCompletely(parentId);
}

async function closeBtwCompletely(parentId) {
  const st = btwOf(parentId);
  const oldSideId = st.sideId;
  const wasWorking = st.status === "working";
  const key = btwDraftKey(parentId);
  const savedDraft = S.drafts[key];
  const photos = draftPhotos.get(key) ?? [];

  // Optimistic teardown
  delete S.drafts[key];
  draftPhotos.delete(key);
  for (const ph of photos) {
    if (ph.url) URL.revokeObjectURL(ph.url);
    deleteUpload(ph.attachment?.id);
  }
  keep();
  st.sideId = undefined;
  st.mode = "none";
  st.status = "idle";
  st.unseen = false;
  st.snippet = "";
  st.messageCount = 0;
  st.dismissed = true;
  if (S.open === parentId) {
    teardownSide();
    renderBtwChrome();
  }
  home();

  if (!oldSideId) {
    toast("Btw draft discarded");
    return;
  }

  try {
    if (wasWorking) {
      await net.ask("orchestration.dispatchCommand", { commandId: uuid(), type: "thread.stop", threadId: oldSideId }).catch(() => {});
    }
    await net.ask("orchestration.dispatchCommand", { commandId: uuid(), type: "thread.delete", threadId: oldSideId });
    toast("Btw closed");
  } catch {
    // Restore collapsed pill on failure and offer retry.
    st.sideId = oldSideId;
    st.dismissed = false;
    st.mode = "collapsed";
    if (savedDraft) S.drafts[key] = savedDraft;
    keep();
    if (S.open === parentId) {
      ensureSideMounted(parentId);
      renderBtwChrome();
    }
    toast("Couldn't close Btw", { action: "Retry", onAction: () => void closeBtwCompletely(parentId) });
  }
}

async function newBtwChat() {
  if (!S.open) return;
  const parentId = S.open;
  if (!isBtwEmpty(parentId)) {
    const choice = await confirmDialog({
      iconSvg: icon("square-pen", 22),
      tone: "danger",
      title: "Start a new Btw?",
      body: "This permanently deletes the current side chat.",
      actions: [
        { label: "Start new", kind: "danger", value: "new", disabled: !!btwOf(parentId).sideId && !net.connected },
        { label: "Cancel", kind: "ghost", value: "cancel" },
      ],
    });
    if (choice !== "new") return;
    await closeBtwCompletely(parentId);
  }
  btwOf(parentId).dismissed = false;
  openBtw(true);
}

async function ensureSideThread(parentId, talk, previewText, previewId) {
  const st = btwOf(parentId);
  if (talk.id) return talk.id;
  const id = uuid();
  const early = { id: previewId, text: previewText };
  talk.sends.set(previewId, null);
  talk.pending.push(early);
  talk.changed();
  try {
    await net.ask("orchestration.dispatchCommand", {
      type: "thread.fork",
      commandId: uuid(),
      createdBy: "user",
      creationSource: "web",
      sourceThreadId: parentId,
      targetThreadId: id,
      sourcePoint: { type: "latest_stable" },
      title: "Side chat",
      sideChat: true,
    });
  } finally {
    talk.pending = talk.pending.filter((one) => one !== early);
  }
  talk.id = id;
  st.sideId = id;
  st.dismissed = false;
  delete S.models[btwDraftKey(parentId)];
  if (!talk.closed) talk.follow();
  return id;
}

async function askSide() {
  const parent = S.open;
  const talk = side;
  if (!parent || !talk) return;
  const problem = photoProblem(draftPhotos.get(btwDraftKey(parent)) ?? []);
  if (problem) return toast(problem);
  const choice = chosen(modelKey("sidebox"));
  const taken = take("sidebox");
  if (!taken.text && !taken.attachments.length) return;
  try {
    const previewId = talk.id ? undefined : uuid();
    const id = await ensureSideThread(parent, talk, taken.text, previewId);
    await dispatch(talk, id, taken.text, choice, taken, previewId);
    taken.done();
    syncBtwState(parent);
  } catch (error) {
    talk.changed();
    taken.back();
    toast(`Btw failed. ${error.message}`);
  }
}

async function sendBtwQuick(parentId, question) {
  const st = btwOf(parentId);
  st.dismissed = false;
  ensureSideMounted(parentId);
  st.mode = "collapsed";
  st.status = "working";
  renderBtwChrome();
  const talk = side;
  const choice = chosen(modelKey("sidebox"));
  try {
    const previewId = talk.id ? undefined : uuid();
    const id = await ensureSideThread(parentId, talk, question, previewId);
    await dispatch(talk, id, question, choice, { text: question, attachments: [] }, previewId);
    syncBtwState(parentId);
  } catch (error) {
    st.status = "error";
    renderBtwChrome();
    toast(`Btw failed. ${error.message}`);
  }
}

/* ---------- Live Updates, Reading Timer & Ticks ---------- */

let waiting;
function changed() {
  waiting ??= setTimeout(() => {
    waiting = undefined;
    if (!S.open) home();
    if (S.open) {
      const st = btwOf(S.open);
      const serverSide = shell.sideOf(S.open);
      if (serverSide && !st.sideId && !st.dismissed) {
        st.sideId = serverSide.id;
        st.mode = "collapsed";
        ensureSideMounted(S.open);
      }
      thead();
      renderTabs();
      main?.changed();
      if (side) {
        side.changed();
        syncBtwState(S.open);
      }
    }
    if (["projects", "usage"].includes(kind)) sheet(kind, true);
    if (!$("ideas-page").hidden) {
      drawIdeaProjects();
      drawIdeas();
    }
  }, 60);
}

const READ_AFTER = 10_000;
let watched;
function read() {
  const thread = shell.threads.get(S.open);
  const covered = document.hidden || kind || isBtwOpen() || isDialogOpen() || isLightboxOpen() || !main?.open.loaded;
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

function tick() {
  const now = Date.now();
  const say = (name, words) => {
    for (const element of document.querySelectorAll(`[data-${name}]`)) {
      const text = words(Number(element.dataset[name]), element);
      if (element.textContent !== text) element.textContent = text;
      // The light over a word draws the same word in white.
      if (element.classList.contains("shimmer") && element.dataset.text !== text) element.dataset.text = text;
    }
  };
  say("clock", (from) => model.runningClock(from, now));
  say("ago", (time) => model.ago(time, now));
  say("left", (time) => model.timeLeft(time - now));
  say("word", (_, element) => `${model.word(element.dataset.word, Math.floor((now - Number(element.dataset.since)) / 1000))}…`);
  say("took", (from) => {
    const seconds = Math.max(0, Math.floor((now - from) / 1000));
    return seconds ? model.took(seconds * 1000) : "0s";
  });
}

// The star of work that goes on changes its picture every 0.12 s, there and back (moving_star in spark.rs).
setInterval(() => {
  const stars = document.querySelectorAll("[data-star]");
  if (!stars.length || document.hidden || reducedMotion.matches) return;
  const round = 2 * (STARS.length - 1);
  const step = Math.floor(performance.now() / 120) % round;
  const html = STAR_PICTURES[Math.min(step, round - step)];
  for (const element of stars) if (element.told !== html) element.innerHTML = element.told = html;
}, 120);

/* ---------- Sheets ---------- */

const GRIP = '<button type="button" class="grip" aria-label="Close"><span class="bar-pill"></span></button>';
const sheetHead = (name, right = "") =>
  `${GRIP}<header class="centered"><h2 class="cut">${esc(name)}</h2><span class="grow"></span>${right || `<button type="button" class="icon-btn plain tap" data-do="close" aria-label="Close">${icon("x", 20)}</button>`}</header>`;

let desktop;
let askingDesktop = false;
/** The version of the laptop app when this phone asked it to update, kept over a reload until the update ends. */
const UPDATING = "slop-factory-desktop-update";
let updateFrom = localStorage.getItem(UPDATING) ?? undefined;
let updateWatch = 0;

function updateEnded(message, done) {
  updateFrom = undefined;
  localStorage.removeItem(UPDATING);
  desktop = { ...desktop, busy: false, message };
  toast(message);
  if (done) void notifyUpdated(message);
}

async function notifyUpdated(message) {
  try {
    await navigator.vibrate?.(30);
  } catch {
    // Not every phone can.
  }
  return message;
}

async function readDesktop(start = false) {
  if (askingDesktop) return;
  askingDesktop = true;
  if (start) {
    updateFrom = desktop?.version ?? "";
    localStorage.setItem(UPDATING, updateFrom);
    desktop = { ...desktop, busy: true, message: "Requesting update…" };
    if (kind === "desktopUpdate") sheet(kind, true);
  }
  try {
    desktop = await net.ask("slop.update", { start });
    if (updateFrom !== undefined && !desktop.busy) {
      // The laptop app restarted on a newer version, or it ended without one: say which.
      if (desktop.version && updateFrom && desktop.version !== updateFrom) {
        updateEnded(`Updated to v${desktop.version}.`, true);
      } else if (!start) {
        updateEnded(desktop.message || (desktop.available === false ? "Updates aren't available on this laptop." : "No update was installed."));
      }
    }
  } catch (error) {
    // While the laptop app restarts it doesn't answer; the update goes on.
    const message = updateFrom !== undefined ? "Restarting the laptop app…" : net.connected ? error.message : "Waiting for your laptop…";
    desktop = { ...desktop, busy: updateFrom !== undefined, message };
  } finally {
    askingDesktop = false;
    if (kind === "desktopUpdate" || kind === "projects" || kind === "menu") sheet(kind, true);
    watchDesktop();
  }
}

/** The words beside Desktop app, in Projects and in the thread menu. */
function desktopStatusHtml() {
  if (desktop?.busy) return `<span class="subtle" style="font-size:14px">Installing…</span>`;
  if (desktop?.available && desktop?.target) return `<span class="update-pill num">Update ${esc(desktop.target)}</span>`;
  return `<span class="subtle" style="font-size:14px">Up to date</span>`;
}

/** Opens the thread menu and asks whether the laptop app can update. */
function openThreadMenu(id) {
  menuThreadId = id;
  sheet("menu");
  if (net.connected) void readDesktop(false);
}

/** Asks again while an update that this phone started is under way, and while its sheet is open. */
function watchDesktop() {
  clearTimeout(updateWatch);
  if (updateFrom === undefined && kind !== "desktopUpdate") return;
  // Often enough that the bar moves with the file, and rarely once it is only waiting.
  const wait = desktop?.stage === "loading" ? 400 : 2500;
  updateWatch = setTimeout(() => void readDesktop(), wait);
}

/** Where the download is, in the same words as the desktop window. Nothing while it is not a known fraction. */
function updateMeter() {
  const size = Number(desktop?.size);
  if (desktop?.stage !== "loading" || !(size > 0)) return null;
  const got = Math.max(0, Math.min(size, Number(desktop.received) || 0));
  const share = got / size;
  const pct = Math.round(share * 100);
  const label = `Downloading: ${Math.floor(got / 1_000_000)} of ${Math.floor(size / 1_000_000)} MB`;
  const bar = `<div class="update-bar" role="progressbar" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100" aria-label="${esc(label)}"><div class="track"><i style="transform:scaleX(${share})"></i></div></div>`;
  return { label, bar };
}

const SHEETS = {
  projects() {
    const recent = shell.recentProjects().filter((p) => p.id !== laptop);
    const showFilter = recent.length > 8;
    const q = projectFilter.trim().toLowerCase();
    const filtered = q ? recent.filter((p) => (p.title ?? "").toLowerCase().includes(q)) : recent;

    const makeRow = (id, label) => {
      const wait = shell.inGroup("input", id === "all" ? undefined : id).length;
      const pill = wait ? `<span class="input-pill num" aria-label="${wait} need you">${wait}</span>` : "";
      const tick = S.project === id ? `<span class="tick">${icon("check", 18)}</span>` : "";
      const row = `<button type="button" class="list-row" data-project="${esc(id)}">${badge(id, 28)}<span class="grow cut">${esc(label)}</span>${pill}${tick}</button>`;
      if (id === "all" || !subscribed) return row;
      const muted = S.mutedProjects.includes(id);
      return `<div class="project-choice">${row}<button type="button" class="project-alert tap" data-project-alert="${esc(id)}" aria-label="Notifications for ${esc(label)}" aria-pressed="${!muted}">${icon(muted ? "bell-off" : "bell", 17)}</button></div>`;
    };

    const g1 = [laptop ? makeRow(laptop, "Home") : "", makeRow("all", "All projects")].filter(Boolean).join("");
    const g2 = filtered.map((p) => makeRow(p.id, p.title)).join("");

    const deskStatus = desktopStatusHtml();

    // At the bottom, within reach of the thumb and right above the keyboard.
    const filterHtml = showFilter
      ? `<div class="sheet-foot"><div class="search-row"><div class="search-wrap">${icon("search", 15)}<input id="proj-search" type="search" value="${esc(projectFilter)}" placeholder="Filter projects" autocomplete="off"></div></div></div>`
      : "";

    return `${sheetHead("Projects")}<div class="body">
      <div class="list">${g1}</div>
      ${g2 ? `<div class="cap">Projects</div><div class="list">${g2}</div>` : ""}
      <div class="cap">Laptop &amp; alerts</div>
      <div class="list">
        <button type="button" class="list-row" data-do="toggleNotify">
          <span class="row-ic">${icon(subscribed && Notification.permission === "granted" ? "bell" : "bell-off", 16)}</span>
          <span class="grow cut">Notifications</span>
          <span class="subtle" style="font-size:14px">${esc(notifyStatusText())}</span>
        </button>
        <button type="button" class="list-row" data-do="desktopUpdate">
          <span class="row-ic">${appMark(18)}</span>
          <span class="grow cut">Desktop app</span>
          ${deskStatus}
          <span class="subtle">${icon("chevron-right", 16)}</span>
        </button>
      </div>
    </div>${filterHtml}`;
  },

  desktopUpdate() {
    const cur = desktop?.version ? `v${desktop.version}` : "";
    const arrow = desktop?.target ? ` → v${desktop.target}` : "";
    const heading = cur ? `${cur}${arrow}` : "Desktop app";
    // A message from before can say the app is up to date while a newer version waits; the offer wins then.
    const meter = updateMeter();
    const status = meter
      ? meter.label
      : desktop?.busy
        ? desktop.message || "Installing…"
        : desktop?.target
          ? `Version ${desktop.target} is ready to install.`
          : desktop?.message || (desktop?.available === false ? "Up to date." : "Checking for updates…");
    const busy = !!desktop?.busy;
    const btnLabel = meter ? "Downloading…" : busy ? "Installing…" : desktop?.target ? `Update to ${desktop.target}` : "Check and install";
    const disabled = busy || desktop?.available === false;
    const bar = meter ? meter.bar : busy ? '<div class="indeterminate"><i></i></div>' : "";
    return `${sheetHead("Desktop app")}<div class="body">
      <div class="update-hero">
        <span class="u-ic">${appMark(64)}</span>
        <h3 class="num">${esc(heading)}</h3>
        <p role="status">${esc(desktop ? status : "Connecting…")}</p>
        ${bar}
      </div>
      <button type="button" class="full-primary tap" data-do="installDesktop"${disabled ? " disabled" : ""}>${esc(btnLabel)}</button>
      <p class="sheet-note" style="text-align:center;margin-top:12px">Restarts the laptop app once active threads finish. Your phone reconnects automatically.</p>
    </div>`;
  },

  usage() {
    const activeId = S.open ? chosen(S.open)?.instanceId : newModel(S.project === "all" ? laptop : S.project)?.instanceId;
    let newest = 0;
    const renderBars = (list) =>
      list
        .map(({ name: what, used, left }) => {
          const col = usageColor(used);
          return `<div class="metric">
            <div class="metric-lbl">${esc(what)}</div>
            <div class="metric-top">
              <span class="metric-pct num" style="color:${col}">${used}%</span>
              <span class="metric-reset num">${left ? `resets in ${esc(left)}` : ""}</span>
            </div>
            <div class="track"><i style="transform:scaleX(${used / 100});background:${col}"></i></div>
          </div>`;
        })
        .join("");
    const cards = accounts().map((one) => {
      const [name, rest] = titleOf(one.instanceId);
      const groups = model.readingGroups(one.usageLimits, Date.now());
      if (groups.length) newest = Math.max(newest, at(one.usageLimits?.checkedAt) ?? 0);
      const body = groups
        .map((group) =>
          group.name
            ? `<div class="metric-group"><div class="metric-group-title">${esc(group.name)}</div>${renderBars(group.readings)}</div>`
            : renderBars(group.readings),
        )
        .join("");
      const inUse = one.instanceId === activeId ? `<span class="in-use-tag">In use</span>` : "";
      return `<div class="acct-card">
        <div class="acct-head">
          ${logo(one.instanceId, 18)}
          <span class="acct-name cut">${esc(name)}${rest ? ` · ${esc(rest)}` : ""}</span>
          ${inUse}
        </div>
        ${body || `<p class="subtle" style="margin:0;font-size:14.5px">${esc(model.noLimits(one.usageLimits))}</p>`}
      </div>`;
    });
    const ago = newest ? model.ago(newest, Date.now()) : "";
    const checked = ago ? `<p class="sheet-note">Checked ${ago === "now" ? "just now" : `${ago} ago`}.</p>` : "";
    const right = `<button type="button" class="icon-btn plain tap" data-do="refresh" aria-label="Refresh limits">${icon("refresh-cw", 18)}</button><button type="button" class="icon-btn plain tap" data-do="close" aria-label="Close">${icon("x", 20)}</button>`;
    return `${sheetHead("AI usage", right)}<div class="body">${cards.join("") || '<p class="sheet-note">No account is switched on.</p>'}${checked}</div>`;
  },

  model() {
    const choice = chosen(modelKey(forBox));
    const ranked = slots();
    const query = modelQuery.trim().toLowerCase();
    const all = modelTab === "all" || !!query || !ranked.length;
    const page = all ? "all" : "fav";
    modelFrom = modelPage && modelPage !== page ? modelPage : "";
    modelPage = page;
    const isNow = (id, slug) => id === choice?.instanceId && (slug === choice?.model || entryOf(choice)?.slug === slug);
    const slotOf = (id, slug) => ranked.findIndex((one) => one.instanceId === id && one.model === slug) + 1;
    const meters = (id, slug) =>
      readingsFor(id, slug)
        .map(
          ({ name, used }) =>
            `<span class="meter"><span>${esc(name === "5-hour" ? "5h" : name === "Weekly" ? "Week" : name)}</span><i style="--u:${used};--c:${usageColor(used)}"></i><b class="num">${used}%</b></span>`,
        )
        .join("");
    const line = (id, slug, slot) => {
      const name = modelName({ instanceId: id, model: slug });
      const email = provider(id)?.auth?.email?.trim() || provider(id)?.displayName || id;
      const color = config.settings.providerInstances?.[id]?.accentColor;
      const dot = color ? `<span class="acct-dot" style="background:${esc(color)}"></span>` : "";
      const tick = isNow(id, slug) ? `<span class="tick">${icon("check", 18)}</span>` : "";
      const starred = slotOf(id, slug);
      const side = all
        ? `<button type="button" class="icon-btn plain tap fav${starred ? " on" : ""}" data-fav="${esc(id)}|${esc(slug)}" aria-label="${starred ? `Remove from Favorites, slot ${starred}` : "Add to Favorites"}">${starred ? `<small class="num">${starred}</small>` : ""}${icon("star", 17)}</button>`
        : ranking
          ? `<button type="button" class="icon-btn plain tap" data-rank="${slot - 1}|-1" aria-label="Move up"${slot === 1 ? " disabled" : ""}>${icon("chevron-up", 18)}</button><button type="button" class="icon-btn plain tap" data-rank="${slot - 1}|1" aria-label="Move down"${slot === ranked.length ? " disabled" : ""}>${icon("chevron-down", 18)}</button><button type="button" class="icon-btn plain tap" data-fav="${esc(id)}|${esc(slug)}" aria-label="Remove from Favorites">${icon("x", 17)}</button>`
          : tick;
      const rank = all ? "" : `<span class="slot num">${slot}</span>`;
      const pick = `<button type="button" class="model-line tap" data-pick="${esc(id)}|${esc(slug)}">${rank}${logo(id, 18)}<span class="grow"><span class="model-name cut">${esc(name)}</span><small class="cut">${dot}${esc(email)}</small><span class="meters">${meters(id, slug)}</span></span></button>`;
      return `<div class="model-row${isNow(id, slug) ? " now" : ""}">${pick}${side}</div>`;
    };
    let rows = "";
    if (all) {
      let last = "";
      for (const one of config.providers) {
        if (one.enabled !== true) continue;
        for (const known of one.models ?? []) {
          const now = isNow(one.instanceId, known.slug);
          if (!now && hidden(one.instanceId).includes(known.slug)) continue;
          if (!query && known.isLegacy && !now && !slotOf(one.instanceId, known.slug)) continue;
          const words = `${known.name ?? ""} ${known.slug} ${one.auth?.email ?? ""}`.toLowerCase();
          if (query && !query.split(/\s+/).every((word) => words.includes(word))) continue;
          if (one.driver !== last) {
            last = one.driver;
            rows += `<div class="cap">${esc(providerShortName(one.instanceId) || one.driver)}</div>`;
          }
          rows += line(one.instanceId, known.slug, 0);
        }
      }
      rows ||= `<p class="sheet-note">No model found.</p>`;
    } else {
      rows = ranked.map((one, place) => line(one.instanceId, one.model, place + 1)).join("");
    }
    const tab = (id, words) =>
      `<button type="button" class="model-tab tap" data-model-tab="${id}" aria-pressed="${(id === "all") === all}">${words}</button>`;
    const edit = !all && ranked.length > 1 ? `<button type="button" class="model-tab tap edit" data-do="rank">${ranking ? "Done ranking" : "Rank"}</button>` : "";
    const note = all
      ? "Tap the star to add a model on an account as the last slot."
      : "Slot 1 starts new chats.";

    return `${sheetHead("Model")}<div class="body">
      <div class="search-wrap">${icon("search", 15)}<input id="model-search" type="search" value="${esc(modelQuery)}" placeholder="Search models and accounts" autocomplete="off"></div>
      <div class="model-tabs">${tab("fav", "Favorites")}${tab("all", "All models")}${edit}<i class="model-underline"></i></div>
      <p class="sheet-note model-note">${note}</p>
      <div class="model-list">${rows}</div>
      <button type="button" class="list-row no-icon" data-do="usage"><span class="grow muted">View usage</span><span class="subtle">${icon("chevron-right", 16)}</span></button>
    </div>`;
  },

  menu() {
    const id = menuThreadId ?? S.open;
    const thread = shell.threads.get(id) ?? (id === S.open ? main?.open.thread : undefined) ?? {};
    const archived = model.isArchived(thread);
    const pinned = !!thread.pinnedAt;
    const unread = model.isUnread(thread);
    const hasSide = hasThreadBtw(id);
    const prov = providerShortName(thread.modelSelection?.instanceId);
    const row = (does, ic, words, icCls = "") =>
      `<button type="button" class="list-row" data-do="${does}"><span class="row-ic${icCls ? ` ${icCls}` : ""}">${icon(ic, 16)}</span><span class="grow cut">${esc(words)}</span></button>`;

    const g1 = [
      id === S.open ? row("menu-btw", "messages-square", hasSide ? "Open Btw" : "Start Btw", "violet") : "",
      row("menu-pin", pinned ? "pin-off" : "pin", pinned ? "Unpin chat" : "Pin chat"),
      model.canBeUnread(thread) ? row("menu-unread", "circle-dot", unread ? "Mark as read" : "Mark as unread") : "",
      row("menu-rename", "pencil", "Rename chat"),
    ]
      .filter(Boolean)
      .join("");

    const g2 = [
      id === S.open ? row("menu-fork", "git-fork", "Fork chat") : "",
      row("ideas", "lightbulb", "Ideas"),
    ]
      .filter(Boolean)
      .join("");

    const g3 = row("menu-shelve", archived ? "archive-restore" : "archive", archived ? "Take out of Archive" : "Move to Archive");
    const g4 = `<button type="button" class="list-row" data-do="desktopUpdate"><span class="row-ic">${appMark(18)}</span><span class="grow cut">Desktop app</span>${desktopStatusHtml()}<span class="subtle">${icon("chevron-right", 16)}</span></button>`;

    return `${GRIP}<div class="menu-head"><button type="button" class="icon-btn plain tap" data-do="close" aria-label="Close">${icon("x", 20)}</button><b>${esc(thread.title || "New thread")}</b><small>${badge(thread.projectId, 14)}<span class="cut">${esc(nameOf(thread.projectId))}${prov ? ` · ${esc(prov)}` : ""}</span></small></div>
    <div class="body">
      <div class="list">${g1}</div>
      <div class="list">${g2}</div>
      <div class="list">${g3}</div>
      <div class="list">${g4}</div>
    </div>`;
  },

  new() {
    return `${sheetHead("New chat")}<div class="body">
      <div class="where-row"><span>In</span><button type="button" class="where-chip tap" data-do="where">${badge(fresh.project, 22)}<span class="cut">${esc(nameOf(fresh.project))}</span>${icon("chevron-down", 14)}</button></div>
      <div class="new-composer-wrap"><div class="box" id="newbox"></div></div>
    </div>`;
  },

  where() {
    const list = [laptop, ...shell.recentProjects().map((one) => one.id)].filter(Boolean);
    const rows = [...new Set(list)]
      .map(
        (id) =>
          `<button type="button" class="list-row" data-where="${esc(id)}">${badge(id, 28)}<span class="grow cut">${esc(nameOf(id))}</span>${fresh.project === id ? `<span class="tick">${icon("check", 18)}</span>` : ""}</button>`,
      )
      .join("");
    return `${sheetHead("Choose project")}<div class="body"><div class="list">${rows}</div></div>`;
  },


};

function sheet(name, again) {
  if (kind === "model" && name !== "model") hideSheet($("model-sheet"));
  const element = $(name === "model" ? "model-sheet" : "sheet");
  const down = again || kind === name ? (element.querySelector(".body")?.scrollTop ?? 0) : 0;
  kind = name;
  const html = SHEETS[name]();
  if (again && element.told === html) return;
  element.told = html;
  if (again && name === "model") {
    // Replacing the search field on every keystroke dismisses the iOS keyboard.
    const next = document.createElement("template");
    next.innerHTML = html;
    const from = modelFrom ? element.querySelector(".model-tab[aria-pressed='true']")?.getBoundingClientRect() : null;
    $("model-search").value = modelQuery;
    for (const selector of [".model-tabs", ".model-note", ".model-list"]) {
      element.querySelector(selector).replaceWith(next.content.querySelector(selector));
    }
    element.querySelector(".body").scrollTop = down;
    settleModel(element, from);
    return;
  }
  element.innerHTML = html;
  element.setAttribute("aria-label", name);
  const body = element.querySelector(".body");
  if (name === "new") box("newbox", "What should the agent do?");
  if (name === "model") {
    const input = $("model-search");
    if (input) {
      input.oninput = () => {
        modelQuery = input.value;
        sheet("model", true);
      };
    }
  }
  if (name === "projects") {
    const filterInput = $("proj-search");
    if (filterInput) {
      filterInput.oninput = () => {
        projectFilter = filterInput.value;
        sheet("projects", true);
        const againInput = $("proj-search");
        if (againInput) {
          againInput.focus();
          againInput.setSelectionRange(againInput.value.length, againInput.value.length);
        }
      };
    }
  }
  if (body) body.scrollTop = down;
  if (name === "model") settleModel(element, null);
  attachSheetDrag({
    sheet: element,
    scrim: $("scrim"),
    baseScrim: 0.56,
    scaleThread: false,
    onDismiss: closeAll,
    reducedMotion,
  });
  if (again) return;
  $("scrim").classList.add("on");
  element.inert = false;
  element.style.transform = "";
  element.classList.add("on");
  const text = $("newbox")?.querySelector("textarea");
  if (text) {
    size(text);
    // Keep focus within the tap so iOS opens the keyboard on the first try.
    if (name === "new") text.focus({ preventScroll: true });
  }
}

function hideSheet(el) {
  el.classList.remove("on", "drag");
  el.inert = true;
  el.style.transform = "";
}

function closeSheet() {
  if (kind !== "model") document.activeElement?.blur();
  kind = null;
  projectFilter = "";
  hideSheet($("model-sheet"));
  hideSheet($("sheet"));
  if (!isBtwOpen()) $("scrim").classList.remove("on");
}

function closeAll() {
  if (kind === "where") return sheet("new");
  if (kind === "model" && forBox === "newbox") {
    hideSheet($("model-sheet"));
    kind = "new";
    return;
  }
  closeSheet();
}

function choose(choice) {
  S.models[modelKey(forBox)] = choice;
  keep();
  refresh(forBox);
  if (forBox === "mainbox") thead();
  closeAll();
}

/* ---------- Ideas ---------- */

let ideas;
let ideaFor;
let savesIdea;
function drawIdeaProjects() {
  const list = [ideaFor, laptop, ...shell.recentProjects().map((one) => one.id)].filter(Boolean);
  const chips = [...new Set(list)]
    .map((id) => {
      const proj = shell.project(id);
      const pColor = proj ? model.colorOf(proj, barColors) : "var(--work)";
      return `<button type="button" class="idea-chip tap${ideaFor === id ? " on" : ""}" data-idea-proj="${esc(id)}" style="--p:${pColor}">${badge(id, 18)}<span class="cut">${esc(nameOf(id))}</span></button>`;
    })
    .join("");
  fill($("ideabox").querySelector(".idea-chips"), chips);
}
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

const tellIdeas = (body, problem) => void askIdeas(body).catch(() => toast(problem));

function hideIdeas() {
  if ($("ideas-page").hidden) return;
  document.activeElement?.blur();
  $("ideas-page").hidden = true;
  if (history.state?.ideas) history.replaceState(null, "");
}

function ideaBox() {
  const text = $("ideabox").querySelector("textarea");
  text.value = S.idea ?? "";
  const syncAdd = () => {
    $("ideabox").querySelector(".idea-add").disabled = !text.value.trim();
  };
  text.oninput = () => {
    S.idea = text.value;
    keep();
    size(text);
    syncAdd();
  };
  syncAdd();
  drawIdeas();
}

function ideaRowHtml({ source, text, done, written, place }) {
  const time = written ? `<small>${esc(written.split(", in ")[0])}</small>` : "";
  return `<div class="swipe-row" data-idea-place="${place}">
    <div class="swipe-bg" aria-hidden="true"><span class="swipe-reveal del">${icon("trash-2", 20)}<span>Delete</span></span></div>
    <div class="swipe-face">
      <div class="idea-row${done ? " done" : ""}">
        <button type="button" class="idea-check tap" role="checkbox" aria-checked="${done}" data-finish="${place}" aria-label="Done">${done ? icon("check", 13) : ""}</button>
        <p class="idea-txt">${esc(text)}${time}</p>
        <button type="button" class="idea-del-btn tap" data-forget="${place}" aria-label="Delete idea">${icon("trash-2", 15)}</button>
      </div>
    </div>
  </div>`;
}

function drawIdeas() {
  const element = $("ideas");
  if ($("ideas-page").hidden) return;
  if (!ideas) return patch(element, [["none", '<p class="sheet-note">Loading…</p>']]);
  const list = ideas.map((idea, place) => ({ ...idea, place })).reverse();
  const openList = list.filter((one) => !one.done);
  const doneList = list.filter((one) => one.done);

  const groups = new Map();
  for (const idea of openList) {
    const name = idea.project ?? OTHER;
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name).push(idea);
  }
  const front = nameOf(ideaFor);
  const order = (name) => (name === front ? 0 : name === OTHER ? 2 : 1);
  const rows = [];
  for (const [name, mine] of [...groups].sort(([a], [b]) => order(a) - order(b))) {
    const id = name === "Home" ? laptop : shell.projects.find((one) => one.title === name)?.id;
    rows.push([
      `head ${name}`,
      `<div class="idea-group-cap">${id ? badge(id, 16) : icon("lightbulb", 15)}<span class="cut">${esc(name)}</span><span class="num">${mine.length}</span></div>`,
    ]);
    for (const item of mine) rows.push([item.source, ideaRowHtml(item)]);
  }
  if (!openList.length) {
    rows.push([
      "none",
      oldPhone()
        ? `<p class="sheet-note">${doneList.length ? "No open ideas." : "No ideas yet. Write one below."}</p>`
        : `<div class="empty-state">${mascot("idea")}<b>${doneList.length ? "No open ideas" : "No ideas yet"}</b><p>Write one below.</p></div>`,
    ]);
  }
  if (doneList.length) {
    rows.push([
      "done-head",
      `<button type="button" class="done-toggle" data-do="toggle-done-ideas" aria-expanded="${doneIdeasOpen}">${icon("chevron-right", 14)}<span>Done · <span class="num">${doneList.length}</span></span></button>`,
    ]);
    if (doneIdeasOpen) {
      for (const item of doneList) rows.push([item.source, ideaRowHtml(item)]);
    }
  }
  patch(element, rows);
  if (!element._swipeBound) {
    element._swipeBound = true;
    setupRowGestures({
      container: element,
      scrollContainer: element,
      enableRight: false,
      fullSwipe: true,
      onFullLeft: (row) => TAPS.forget(row.dataset.ideaPlace),
    });
  }
}

async function keepIdea() {
  const text = (S.idea ?? "").trim();
  if (!text || savesIdea) return;
  savesIdea = true;
  try {
    await askIdeas({ op: "idea.add", text, where: nameOf(ideaFor) });
    if ((S.idea ?? "").trim() !== text) return;
    delete S.idea;
    keep();
    if (!$("ideabox")) return;
    const field = $("ideabox").querySelector("textarea");
    field.value = "";
    field.oninput();
  } catch {
    toast("Idea not saved. Your text is still here.");
  } finally {
    savesIdea = false;
  }
}

/* ---------- Thread Mutations (with Undo Toasts) ---------- */

function togglePinThread(id) {
  const thread = shell.threads.get(id);
  if (!thread) return;
  const pinned = !!thread.pinnedAt;
  const nextType = pinned ? "thread.unpin" : "thread.pin";
  const undoType = pinned ? "thread.pin" : "thread.unpin";
  tell(pinned ? "Could not unpin chat" : "Could not pin chat", { type: nextType, threadId: id });
  toast(pinned ? "Unpinned" : "Pinned", () => tell("Could not undo pin", { type: undoType, threadId: id }));
}

function toggleUnreadThread(id, leaveIfOpen = false) {
  const thread = shell.threads.get(id);
  if (!thread || !model.canBeUnread(thread)) return;
  const unread = model.isUnread(thread);
  if (leaveIfOpen && S.open === id) back();
  if (unread) {
    const visitedAt = new Date(Math.max(Date.now(), at(thread.latestRunCompletedAt) ?? 0)).toISOString();
    tell("Could not mark as read", { type: "thread.visit", threadId: id, visitedAt, opened: true });
    toast("Marked as read", () => tell("Could not mark as unread", { type: "thread.mark-unread", threadId: id }));
  } else {
    if (thread.settledAt) tell("Could not move chat", { type: "thread.unsettle", threadId: id, reason: "user" });
    tell("Could not mark as unread", { type: "thread.mark-unread", threadId: id });
    toast("Marked as unread", () => {
      const visitedAt = new Date(Math.max(Date.now(), at(thread.latestRunCompletedAt) ?? 0)).toISOString();
      tell("Could not mark as read", { type: "thread.visit", threadId: id, visitedAt, opened: true });
    });
  }
}

function toggleArchiveThread(id, leaveIfOpen = false) {
  const thread = shell.threads.get(id);
  if (!thread) return;
  const archived = model.isArchived(thread);
  const failed = "Could not move chat";
  if (!archived && model.group(thread) === "working") return toast("This chat is still running. Stop it first.");
  if (leaveIfOpen && S.open === id) back();
  const restore = () => tell(failed, { type: "thread.unsettle", threadId: id, reason: "user" });
  if (archived) {
    restore();
    toast("Restored from Archive", () => tell(failed, { type: "thread.settle", threadId: id }));
    return;
  }
  const settle = () => tell(failed, { type: "thread.settle", threadId: id });
  toast("Moved to Archive", restore);
  if (!["approval", "input", "action"].includes(model.status(thread))) return settle();
  command("Could not stop chat", { type: "thread.stop", threadId: id })
    .then(() => settleOnceStopped(id, settle, Date.now() + 10_000))
    .catch(() => {});
}

function settleOnceStopped(id, settle, limit) {
  const thread = shell.threads.get(id);
  if (!thread) return;
  if (!["approval", "input", "action", "working", "preparing"].includes(model.status(thread))) return settle();
  if (Date.now() > limit) return toast("Chat did not stop, so it was not archived.");
  setTimeout(() => settleOnceStopped(id, settle, limit), 250);
}

async function renameThread(id) {
  const thread = shell.threads.get(id) ?? (id === S.open ? main?.open.thread : undefined);
  if (!thread) return;
  const next = await promptDialog({ title: "Rename chat", value: thread.title || "", placeholder: "Chat title", confirmLabel: "Save" });
  if (!next || next === thread.title) return;
  await command("Could not rename chat", { type: "thread.metadata.update", threadId: id, title: next });
  toast("Renamed");
}

/* ---------- Limits ---------- */

function limits(id, again) {
  net.ask("server.refreshProviders", { limitsOnly: true, fresh: again, ...(id ? { instanceId: id } : {}) }).then(
    () => again && toast("Usage updated"),
    (error) => again && toast(`Could not refresh usage. ${error.message}`),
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

/* ---------- Actions (DO & TAPS) ---------- */

const DO = {
  projects() {
    projectFilter = "";
    sheet("projects");
    if (net.connected) void readDesktop(false);
  },
  desktopUpdate() {
    desktop = undefined;
    sheet("desktopUpdate");
    void readDesktop(false);
  },
  toggleNotify: () => void toggleNotifications(),
  dismissAlerts() {
    if (changingAlerts || subscribed) return;
    S.alertsOff = true;
    keep();
    drawAlerts();
  },
  installDesktop: () => void readDesktop(true),
  usage() {
    sheet("usage");
    if (accounts().some(oldLimits)) limits(undefined, false);
  },
  refresh: () => limits(undefined, true),
  rank() {
    ranking = !ranking;
    sheet("model", true);
  },
  new() {
    // From a chat, a new chat starts in that chat's project.
    const inChat = S.open ? (shell.threads.get(S.open) ?? main?.open.thread)?.projectId : undefined;
    fresh = { project: inChat ?? (S.project === "all" ? (fresh.project ?? laptop) : S.project) };
    if (!fresh.project) return toast("Still loading. Try again in a moment.");
    sheet("new");
  },
  ideas() {
    const here = S.open ? (shell.threads.get(S.open) ?? main?.open.thread)?.projectId : S.project === "all" ? undefined : S.project;
    ideaFor = here ?? ideaFor ?? laptop;
    if (!ideaFor) return toast("Still loading. Try again in a moment.");
    closeSheet();
    if (S.open) {
      if (!history.state?.ideas) history.pushState({ ideas: true }, "");
      show(undefined);
    }
    $("ideas-page").hidden = false;
    drawIdeaProjects();
    ideaBox();
    size($("ideabox").querySelector("textarea"));
    home();
    askIdeas({ op: "ideas" }).catch(() => {
      if (!$("ideas-page").hidden && !ideas) fill($("ideas"), '<p class="sheet-note">Could not load ideas. Reopen this tab to retry.</p>');
    });
  },
  "toggle-done-ideas"() {
    doneIdeasOpen = !doneIdeasOpen;
    drawIdeas();
  },
  keepIdea,
  where: () => sheet("where"),
  back,
  menu() {
    openThreadMenu(S.open);
  },
  "rename-open": () => void renameThread(S.open),
  "menu-btw"() {
    closeSheet();
    openBtw(false);
  },
  "menu-pin"() {
    const id = menuThreadId ?? S.open;
    closeSheet();
    togglePinThread(id);
  },
  "menu-unread"() {
    const id = menuThreadId ?? S.open;
    closeSheet();
    toggleUnreadThread(id, id === S.open);
  },
  "menu-rename"() {
    const id = menuThreadId ?? S.open;
    closeSheet();
    void renameThread(id);
  },
  "menu-fork"() {
    closeSheet();
    void forkFromPhone(main, S.open);
  },
  "menu-shelve"() {
    const id = menuThreadId ?? S.open;
    closeSheet();
    toggleArchiveThread(id, id === S.open);
  },
  close: closeAll,
  "btw-expand": () => openBtw(false),
  "btw-collapse": () => collapseBtw(),
  "btw-close-sheet": () => void requestCloseBtw("sheet"),
  "btw-close-pill": () => void requestCloseBtw("pill"),
  "btw-new": () => void newBtwChat(),
  "btw-add"() {
    if (!S.open) return;
    const st = btwOf(S.open);
    if (!st.sideId) return;
    const label = st.messageCount > 0 ? `Btw · ${st.messageCount} message${st.messageCount === 1 ? "" : "s"}` : "Btw chat";
    S.chips[S.open] = { id: st.sideId, label };
    collapseBtw();
    redraw("mainbox");
    $("mainbox")?.querySelector("textarea")?.focus({ preventScroll: true });
    toast("Added to chat");
  },
  "to-bottom"() {
    if (!main) return;
    main.stick = true;
    main.hasNewContent = false;
    main.showToBottom = false;
    main.element.scrollTo({ top: main.element.scrollHeight, behavior: reducedMotion.matches ? "auto" : "smooth" });
    renderToBottom();
  },
  "search-clear"() {
    searchQuery = "";
    const input = $("home-search");
    if (input) {
      input.value = "";
      input.focus();
    }
    home();
  },
  "search-cancel"() {
    searchQuery = "";
    searchFocused = false;
    const input = $("home-search");
    if (input) {
      input.value = "";
      input.blur();
    }
    home();
  },
  "toggle-always"() {
    approveAlways = !approveAlways;
    dock();
  },
  "review-dock"() {
    document.activeElement?.blur();
  },
  "toast-act"() {
    toastAction?.();
    $("toast").classList.remove("on");
  },
  more() {
    more += 100;
    home();
  },
  unchip() {
    delete S.chips[S.open];
    redraw("mainbox");
  },
  dismiss() {
    const request = main?.open.request();
    if (request) tell("The question was not dismissed", { type: "thread.user-input.dismiss", threadId: S.open, requestId: request.id });
  },
  "q-back"() {
    const request = main?.open.request();
    const mine = answers.get(request?.id);
    if (mine && mine.number > 0) {
      mine.number--;
      dock();
    }
  },
  answered() {
    const request = main?.open.request();
    const mine = answers.get(request?.id);
    if (mine) answer(request, mine);
  },
  goon: () => void goOn(),
  switch() {
    const spare = spareFor(chosen(S.open), 100);
    if (spare) void goOn(spare);
  },
  resume() {
    const limit = main?.open.limit();
    if (!limit) return;
    const known = shell.threads.get(S.open)?.limitRecovery;
    const autoResume = !(known?.autoResume && known.runId === limit.runId);
    const limitRecovery = { runId: limit.runId, resetAt: limit.failure?.resetAt, autoResume };
    tell("Could not change auto-resume", { type: "thread.metadata.update", threadId: S.open, limitRecovery });
  },
  "speech-rate": () => cycleSpeechRate(),
  "speech-prev": () => stepSpeech(-1),
  "speech-next": () => stepSpeech(1),
  "speech-toggle": () => pauseOrResumeSpeech(),
  "speech-stop": () => stopSpeech(),
  "speech-seek"(_, button) {
    const count = speech.chunks.length;
    if (count < 2) return;
    const ratio = Number(button.dataset.at);
    const index = Math.round((Number.isFinite(ratio) ? ratio : 0) * (count - 1));
    stepSpeech(index - speech.index);
  },
  "copy-code"(_, button) {
    const code = button.closest("figure.code")?.querySelector("pre code");
    if (!code) return;
    const orig = button.innerHTML;
    void copyText(code.textContent ?? "").then((ok) => {
      if (ok) flashCopied(button, orig);
      else toast("Could not copy code");
    });
  },
  "code-more"(_, button) {
    const fig = button.closest("figure.code");
    if (!fig) return;
    const wasClamped = fig.classList.toggle("clamped");
    button.textContent = wasClamped ? `Show all ${fig.dataset.lines} lines` : "Show less";
  },
};

const TAPS = {
  projectAlert: (id) => void toggleProjectAlerts(id),
  retryPic(key) {
    retryPicture(key);
  },
  retryDetail(itemId, button) {
    const talk = button.closest("#sidetalk") ? side : main;
    talk?.outputs.delete(itemId);
    talk?.paint();
  },
  openThread(id) {
    if (!id) return;
    if (isBtwOpen()) collapseBtw();
    if (S.open === id) return;
    openThread(id);
  },
  openFile(address, button) {
    const talk = button.closest("#sidetalk") ? side : main;
    openFileLink(address, talk?.id ?? S.open);
  },
  openAttachment(id, button) {
    openAttachment(id, button.dataset.fileName, button.dataset.fileMime);
  },
  previewImg(src, button) {
    const scope = button.closest("#sidetalk, #talk, .draft-photos") ?? document;
    const nodes = [...scope.querySelectorAll("[data-preview-img]")];
    const items = nodes.map((el) => ({
      src: el.dataset.previewImg,
      name: el.dataset.previewName || "Photo",
    }));
    const index = Math.max(0, nodes.indexOf(button));
    openLightbox(items.length ? items : [{ src, name: button.dataset.previewName || "Photo" }], index);
  },
  lbPrev() {
    stepLightbox(-1);
  },
  lbNext() {
    stepLightbox(1);
  },
  lbClose() {
    closeLightbox();
  },
  lbRetry() {
    if (!lightbox) return;
    const current = lightbox.items[lightbox.index];
    if (!current) return;
    current.failed = false;
    renderLightbox();
  },
  slash(name, button) {
    const boxEl = button.closest(".box");
    const text = boxEl.querySelector("textarea");
    if (!/^\/[\w-]*$/.test(text.value)) return;
    text.value = `/${name} `;
    text.oninput();
    if (["model", "idea"].includes(name) || (name === "fork" && boxEl.id === "mainbox")) void send(boxEl.id);
    else text.focus();
  },
  do: (what, button) => DO[what]?.(what, button),
  copyMsg(key, button) {
    const talk = button.closest("#sidetalk") ? side : main;
    const text = talk?.rawText.get(key);
    if (!text) return;
    const orig = button.innerHTML;
    void copyText(text).then((ok) => {
      if (ok) flashCopied(button, orig);
      else toast("Could not copy text");
    });
  },
  forkRun(runId) {
    void forkFromPhone(main, S.open, runId);
  },
  replyMsg(key, button) {
    const text = main?.rawText.get(key);
    const message = button.dataset.replyId;
    if (!S.open || !text || !message) return;
    const reply = replyRecord(config.environment, S.open, message, text);
    S.chips[S.open] = { label: reply.label, reply };
    redraw("mainbox");
    $("mainbox")?.querySelector("textarea")?.focus({ preventScroll: true });
  },
  readMsg(key, button) {
    const talk = button.closest("#sidetalk") ? side : main;
    const text = talk?.rawText.get(key);
    if (!text) return;
    toggleSpeech(key, text);
  },
  rowPin(id) {
    homeRowGestures?.closeOpen();
    togglePinThread(id);
  },
  rowArch(id) {
    homeRowGestures?.closeOpen();
    toggleArchiveThread(id, false);
  },
  rowUnread(id) {
    homeRowGestures?.closeOpen();
    toggleUnreadThread(id, false);
  },
  ideaProj(id) {
    ideaFor = id;
    drawIdeaProjects();
  },
  finish(place) {
    const item = ideas?.[Number(place)];
    if (!item) return;
    const { source, done } = item;
    tellIdeas({ op: "idea.done", source, done: !done }, "Could not update idea.");
    if (!done) toast("Marked as done", () => tellIdeas({ op: "idea.undo" }, "Could not undo."));
  },
  forget(place) {
    const item = ideas?.[Number(place)];
    if (!item) return;
    const { source } = item;
    tellIdeas({ op: "idea.delete", source }, "Could not delete idea.");
    toast("Idea deleted", () => tellIdeas({ op: "idea.undo" }, "Could not restore idea."));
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
    if (photo.url) URL.revokeObjectURL(photo.url);
    deleteUpload(photo.attachment?.id);
    photosChanged(key);
  },
  tab(name) {
    const from = $("ideas-page").hidden ? S.tab : "ideas";
    // The group of the open chat is the lit tab; another tab keeps the chat for when its group is chosen again.
    const here = S.open ? $("app").dataset.group : undefined;
    if (S.open && name !== here) keepChat(here, S.open);
    if (name === "ideas") {
      if ($("ideas-page").hidden) {
        const wasOpen = !!S.open;
        DO.ideas();
        if (!wasOpen) slideIn($("ideas-page"), from, name);
        return;
      }
      return $("ideas").scrollTo({ top: 0, behavior: reducedMotion.matches ? "auto" : "smooth" });
    }
    const again = name === here ? undefined : keptChat(name);
    if (again) {
      hideIdeas();
      S.tab = name;
      more = 0;
      $("list").scrollTop = 0;
      return S.open ? replaceThread(again) : openThread(again);
    }
    if (S.open) {
      // The lit tab again leaves the chat for its group's list, and forgets it there.
      if (name === here) delete keptChats[name];
      S.tab = name;
      more = 0;
      $("list").scrollTop = 0;
      return back();
    }
    if ($("ideas-page").hidden && S.tab === name) return void $("list").scrollTo({ top: 0, behavior: reducedMotion.matches ? "auto" : "smooth" });
    hideIdeas();
    S.tab = name;
    more = 0;
    home();
    $("list").scrollTop = 0;
    slideIn($("group"), from, name);
  },
  open(id, button) {
    const swipeRow = button.closest(".swipe-row");
    if (swipeRow?.dataset.swiped || swipeRow?.classList.contains("swiped-left")) {
      homeRowGestures?.closeOpen();
      return;
    }
    openThread(id);
  },
  fold(key, button) {
    const talk = button.closest("#sidetalk") ? side : main;
    if (!talk.opened.delete(key)) talk.opened.add(key);
    talk.stick = false;
    talk.flowNext = true;
    talk.paint();
  },
  now: (runId) => tell("Agent did not stop to read it", { type: "run.read-now", threadId: S.open, runId }),
  answer: (place) => pick(Number(place)),
  decide(decision) {
    const request = main?.open.request();
    if (!request) return;
    const finalDecision = decision === "accept" && approveAlways ? "acceptForSession" : decision;
    approveAlways = false;
    tell("Answer did not reach agent", { ...respond(request), decision: finalDecision });
  },
  start(run) {
    const live = main?.open.liveRun();
    const to = { threadId: S.open };
    if (live) tell("Message still waits", { type: "queued-message.promote-to-steer", ...to, queuedRunId: run, targetRunId: live.id });
    else tell("Message still waits", { type: "queued-run.start", ...to, runId: run });
  },
  cancel(run) {
    const text = main?.open.messages.get(main.open.runs.get(run)?.userMessageId);
    command("Message still waits", { type: "queued-run.cancel", threadId: S.open, runId: run })
      .then(() => {
        if (!text) return;
        S.drafts[S.open] = [S.drafts[S.open], text].filter(Boolean).join("\n\n");
        redraw("mainbox");
      })
      .catch(() => {});
  },
  send: (place) => void send(place),
  model(place) {
    forBox = place;
    [modelTab, modelQuery, ranking, modelPage] = ["fav", "", false, ""];
    sheet("model");
  },
  project(id) {
    S.project = id;
    more = 0;
    keep();
    closeSheet();
    home();
    $("list").scrollTop = 0;
  },
  where(project) {
    fresh = { project };
    sheet("new");
  },
  pick(value) {
    const [id, slug] = value.split("|");
    choose(choiceFor(chosen(modelKey(forBox)), id, slug));
  },
  // Not `star`: `data-star` is the moving star of work, whose picture changes every 0.12 s.
  fav(value) {
    const [id, slug] = value.split("|");
    const on = !(config.settings.favorites ?? []).some((one) => one.provider === id && one.model === slug);
    setFavorite(id, slug, on);
    sheet("model", true);
  },
  rank(value) {
    const [from, step] = value.split("|").map(Number);
    const list = slots();
    const to = from + step;
    if (to < 0 || to >= list.length) return;
    [list[from], list[to]] = [list[to], list[from]];
    const shown = new Set(list.map((one) => `${one.instanceId}|${one.model}`));
    const off = (config.settings.favorites ?? [])
      .map((one) => ({ instanceId: one.provider, model: one.model }))
      .filter((one) => !shown.has(`${one.instanceId}|${one.model}`));
    saveSlots([...list, ...off]);
    sheet("model", true);
  },
  modelTab(value) {
    modelTab = value;
    modelQuery = "";
    sheet("model", true);
  },
};

/** The line under the chosen tab glides, and the list fades and slides a little. The first open stays still. */
function settleModel(element, from) {
  const bar = element.querySelector(".model-underline");
  const tab = element.querySelector(".model-tab[aria-pressed='true']");
  if (bar && tab) {
    const home = bar.parentElement.getBoundingClientRect();
    const box = tab.getBoundingClientRect();
    const left = box.left - home.left;
    const width = box.width;
    if (from && !reducedMotion.matches && bar.animate) {
      bar.animate(
        [
          { left: `${from.left - home.left}px`, width: `${from.width}px` },
          { left: `${left}px`, width: `${width}px` },
        ],
        { duration: 240, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
      );
    }
    bar.style.left = `${left}px`;
    bar.style.width = `${width}px`;
  }
  const list = element.querySelector(".model-list");
  if (modelFrom && list?.animate && !reducedMotion.matches) {
    const offset = modelPage === "all" ? 8 : -8;
    list.animate(
      [
        { transform: `translateX(${offset}px)`, opacity: 0.45 },
        { transform: "none", opacity: 1 },
      ],
      { duration: 240, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
  }
  modelFrom = "";
}

/* ---------- Fullscreen Photo Lightbox (#lightbox) ---------- */

let lightbox = null;
/** A swipe in progress, or 0. A second swipe waits until this one eases into place. */
let lbSettle = 0;
/** Bumps on each dismiss paint, so a snap-back does not clear a newer drag. */
let lbDismissToken = 0;
let lbDrag = null;
/** The next click is the end of a swipe, so it must not zoom or close. */
let lbDragged = false;
const isLightboxOpen = () => !!lightbox;

function lightboxItem(offset) {
  const n = lightbox.items.length;
  return lightbox.items[(lightbox.index + offset + n) % n];
}

function lightboxBroken(item) {
  const open = item.src.startsWith("blob:")
    ? ""
    : `<a class="dock-btn primary tap" href="${esc(item.src)}" target="_blank" rel="noopener noreferrer">${icon("external-link", 15)}Open</a>`;
  return `<div class="lb-error">${icon("circle-alert", 28)}<b>Could not load photo</b><p class="cut">${esc(item.name)}</p><div class="lb-error-acts"><button type="button" class="dock-btn tap" data-lb-retry="1">${icon("refresh-cw", 15)}Retry</button>${open}</div></div>`;
}

function lightboxSlide(item, current) {
  const mark = current ? " current" : "";
  if (!item) return `<div class="lb-slide${mark}"></div>`;
  if (item.failed) return `<div class="lb-slide${mark}">${lightboxBroken(item)}</div>`;
  return `<div class="lb-slide${mark}"><img src="${esc(item.src)}" alt="${esc(item.name)}" draggable="false"></div>`;
}

/** Gives each photo the width of the screen and reports that width. The row is translated in pixels from there. */
function layoutLightbox() {
  const stage = $("lightbox").querySelector(".lb-stage");
  const track = stage?.querySelector(".lb-track");
  if (!stage || !track) return 0;
  const width = stage.clientWidth;
  for (const slide of track.children) {
    slide.style.width = `${width}px`;
    slide.style.flexBasis = `${width}px`;
  }
  track.style.width = `${width * track.children.length}px`;
  return width;
}

/** Parks the row so the current photo fills the screen, with `px` extra from a finger. */
function placeLightboxTrack(px, transition) {
  const track = $("lightbox").querySelector(".lb-track");
  if (!track || !lightbox) return null;
  const width = layoutLightbox();
  const pages = lightbox.items.length > 1 ? 1 : 0;
  track.style.transition = transition || "none";
  track.style.transform = `translate3d(${Math.round(-width * pages + px)}px, 0, 0)`;
  return track;
}

/** Puts the arrows on the vertical middle of the photo. A wide photo sits below the header, not at the screen's middle. */
function placeLightboxArrows() {
  const stage = $("lightbox")?.querySelector(".lb-stage");
  const photo = stage?.querySelector(".lb-slide.current img, .lb-slide.current .lb-error");
  if (!stage || !photo) return;
  const box = photo.getBoundingClientRect();
  if (box.height < 2 || box.width < 2) return;
  const stageBox = stage.getBoundingClientRect();
  stage.style.setProperty("--lb-nav-y", `${box.top - stageBox.top + box.height / 2}px`);
}

function openLightbox(items, index = 0) {
  if (!items?.length) return;
  lbSettle = 0;
  lbDrag = null;
  lightbox = { items, index: Math.max(0, Math.min(index, items.length - 1)) };
  renderLightbox();
  const el = $("lightbox");
  el.hidden = false;
  placeLightboxTrack(0, "none");
  placeLightboxArrows();
  requestAnimationFrame(() => {
    el.classList.add("on");
    placeLightboxArrows();
  });
}

function closeLightbox(skipFade) {
  if (!lightbox) return;
  lightbox = null;
  lbSettle = 0;
  lbDrag = null;
  const el = $("lightbox");
  if (skipFade || reducedMotion.matches) {
    el.classList.remove("on");
    el.hidden = true;
    el.innerHTML = "";
    return;
  }
  el.classList.remove("on");
  setTimeout(() => {
    if (!lightbox) {
      el.hidden = true;
      el.innerHTML = "";
    }
  }, 180);
}

/** How far a downward drag has pulled the photo off its rest, for the Photos-style dismiss. */
function lightboxPull(dx, dy, height) {
  const drop = Math.max(0, dy);
  const fade = Math.min(1, drop / (height * 0.55));
  const scale = 1 - Math.min(0.2, (drop / height) * 0.32);
  const radius = Math.min(22, drop * 0.06);
  return { fade, scale, radius };
}

function lightboxShouldClose(dx, dy, vy, height) {
  const flung = dy > 40 && vy > 0.5;
  const far = dy > Math.max(96, height * 0.16);
  return (flung || far) && dy > Math.abs(dx) * 0.6;
}

/** Moves the open photo with the finger. The black behind it fades and the photo shrinks, as in Photos. */
function paintLightboxDismiss(dx, dy, animate) {
  const root = $("lightbox");
  const slide = root.querySelector(".lb-slide.current");
  if (!slide) return;
  const token = ++lbDismissToken;
  const height = root.clientHeight || 1;
  const pull = lightboxPull(dx, dy, height);
  const motion = animate && !reducedMotion.matches;
  const ease = "320ms cubic-bezier(0.22, 1, 0.36, 1)";
  const home = animate && dx === 0 && dy === 0;
  slide.style.transition = motion ? `transform ${ease}` : "none";
  slide.style.transform = home ? "translate3d(0, 0, 0) scale(1)" : `translate3d(${dx}px, ${dy}px, 0) scale(${pull.scale})`;
  const photo = slide.querySelector("img");
  if (photo) {
    photo.style.transition = motion ? `border-radius ${ease}` : "none";
    photo.style.borderRadius = home ? "0px" : `${pull.radius}px`;
  }
  const backdrop = root.querySelector(".lb-backdrop");
  if (backdrop) {
    backdrop.style.transition = motion ? `opacity ${ease}` : "none";
    backdrop.style.opacity = String(0.96 * (1 - (home ? 0 : pull.fade)));
  }
  for (const node of root.querySelectorAll(".lb-bar, .lb-nav")) {
    node.style.transition = motion ? `opacity ${ease}` : "none";
    node.style.opacity = String(home ? 1 : Math.max(0, 1 - pull.fade * 1.5));
  }
  if (!home) return;
  setTimeout(() => {
    if (token !== lbDismissToken) return;
    slide.style.transition = "";
    if (photo) {
      photo.style.transition = "";
      photo.style.borderRadius = "";
    }
    if (backdrop) backdrop.style.transition = "";
    for (const node of root.querySelectorAll(".lb-bar, .lb-nav")) node.style.transition = "";
  }, motion ? 360 : 0);
}

/** Carries the photo off the bottom, then removes the preview. The page is already showing through. */
function flyLightboxOff(dx, dy, vy) {
  if (reducedMotion.matches) {
    closeLightbox(true);
    return;
  }
  const root = $("lightbox");
  const slide = root.querySelector(".lb-slide.current");
  if (!slide) {
    closeLightbox(true);
    return;
  }
  lbSettle = 1;
  const height = root.clientHeight || 800;
  const ms = 260;
  const endY = Math.max(dy, 0) + height * 0.75 + Math.max(0, vy) * 160;
  slide.style.transition = `transform ${ms}ms cubic-bezier(0.4, 0, 1, 1)`;
  slide.style.transform = `translate3d(${dx}px, ${endY}px, 0) scale(0.84)`;
  const photo = slide.querySelector("img");
  if (photo) {
    photo.style.transition = `border-radius ${ms}ms linear`;
    photo.style.borderRadius = "22px";
  }
  const backdrop = root.querySelector(".lb-backdrop");
  if (backdrop) {
    backdrop.style.transition = `opacity ${ms}ms linear`;
    backdrop.style.opacity = "0";
  }
  for (const node of root.querySelectorAll(".lb-bar, .lb-nav")) {
    node.style.transition = "opacity 120ms linear";
    node.style.opacity = "0";
  }
  setTimeout(() => closeLightbox(true), ms);
}

function commitLightbox(delta) {
  if (!lightbox) return;
  const n = lightbox.items.length;
  lightbox.index = (lightbox.index + delta + n) % n;
  renderLightbox();
}

/** Eases the row to `px` and then swaps in the photo that landed, so the next swipe starts from the middle again. */
function glideLightbox(px, then) {
  if (reducedMotion.matches) {
    then();
    return;
  }
  const track = $("lightbox").querySelector(".lb-track");
  const width = layoutLightbox();
  const pages = lightbox && lightbox.items.length > 1 ? 1 : 0;
  const next = `translate3d(${Math.round(-width * pages + px)}px, 0, 0)`;
  if (!track || track.style.transform === next) {
    then();
    return;
  }
  track.style.transition = "transform 220ms cubic-bezier(0.22, 1, 0.36, 1)";
  track.style.transform = next;
  const token = ++lbSettle;
  const done = (event) => {
    if (token !== lbSettle) return;
    if (event && event.target !== track) return;
    if (event?.propertyName && event.propertyName !== "transform") return;
    lbSettle = 0;
    track.removeEventListener("transitionend", done);
    then();
  };
  track.addEventListener("transitionend", done);
  setTimeout(done, 320);
}

function stepLightbox(delta) {
  if (!lightbox || lightbox.items.length < 2 || lbSettle || lbDrag) return;
  const width = layoutLightbox() || 1;
  if (reducedMotion.matches) {
    commitLightbox(delta);
    return;
  }
  glideLightbox(delta > 0 ? -width : width, () => commitLightbox(delta));
}

function renderLightbox() {
  if (!lightbox) return;
  const { items, index } = lightbox;
  const current = items[index];
  const nav =
    items.length > 1
      ? `<button type="button" class="lb-nav prev tap" data-lb-prev="1" aria-label="Previous photo">${icon("chevron-left", 24)}</button><button type="button" class="lb-nav next tap" data-lb-next="1" aria-label="Next photo">${icon("chevron-right", 24)}</button>`
      : "";
  const slides =
    items.length > 1
      ? `${lightboxSlide(lightboxItem(-1), false)}${lightboxSlide(current, true)}${lightboxSlide(lightboxItem(1), false)}`
      : lightboxSlide(current, true);
  $("lightbox").innerHTML = `<div class="lb-backdrop"></div><div class="lb-stage"><div class="lb-track">${slides}</div>${nav}</div>
    <header class="lb-bar">
      <button type="button" class="lb-btn tap" data-lb-close="1" aria-label="Close preview">${icon("x", 20)}</button>
    </header>`;
  if (!$("lightbox").hidden) placeLightboxTrack(0, "none");
  const photo = $("lightbox").querySelector(".lb-slide.current img");
  if (photo && current.zoom && current.zoom.scale > 1) paintLightboxZoom(photo, current.zoom, false);
  if (photo && !photo.complete) photo.addEventListener("load", placeLightboxArrows, { once: true });
  else placeLightboxArrows();
}

const LB_ZOOM_MIN = 1;
const LB_ZOOM_MAX = 4;

function lightboxPhoto() {
  return $("lightbox")?.querySelector(".lb-slide.current img") ?? null;
}

/** Where the photo sits before zoom, and the screen it may pan inside. */
function lightboxView(img) {
  const slide = img.parentElement;
  const box = slide.getBoundingClientRect();
  const screen = img.closest(".lb-stage").getBoundingClientRect();
  const style = getComputedStyle(slide);
  const padL = parseFloat(style.paddingLeft) || 0;
  const padR = parseFloat(style.paddingRight) || 0;
  const padT = parseFloat(style.paddingTop) || 0;
  const padB = parseFloat(style.paddingBottom) || 0;
  return {
    cx: box.left + padL + (box.width - padL - padR) / 2,
    cy: box.top + padT + (box.height - padT - padB) / 2,
    left: screen.left,
    right: screen.right,
    top: screen.top,
    bottom: screen.bottom,
  };
}

function lightboxZoomOf(item) {
  if (!item.zoom) item.zoom = { scale: 1, x: 0, y: 0 };
  return item.zoom;
}

/** Keeps a zoomed photo on the screen. At normal size the pan goes back to zero. */
function clampLightboxZoom(img, zoom) {
  zoom.scale = Math.min(LB_ZOOM_MAX, Math.max(LB_ZOOM_MIN, zoom.scale));
  if (zoom.scale === 1) {
    zoom.x = 0;
    zoom.y = 0;
    return;
  }
  const view = lightboxView(img);
  const halfW = (img.offsetWidth * zoom.scale) / 2;
  const halfH = (img.offsetHeight * zoom.scale) / 2;
  const wide = halfW * 2 > view.right - view.left;
  const tall = halfH * 2 > view.bottom - view.top;
  if (!wide) zoom.x = 0;
  else zoom.x = Math.min(view.left - view.cx + halfW, Math.max(view.right - view.cx - halfW, zoom.x));
  if (!tall) zoom.y = 0;
  else zoom.y = Math.min(view.top - view.cy + halfH, Math.max(view.bottom - view.cy - halfH, zoom.y));
}

function paintLightboxZoom(img, zoom, animate) {
  img.classList.toggle("lb-zoom-anim", animate && !reducedMotion.matches);
  const flat = zoom.scale === 1 && zoom.x === 0 && zoom.y === 0;
  img.style.transform = flat ? "" : `translate(${zoom.x}px, ${zoom.y}px) scale(${zoom.scale})`;
  for (const button of img.closest(".lb-stage")?.querySelectorAll(".lb-nav") ?? []) button.hidden = zoom.scale > 1;
  if (zoom.scale === 1) placeLightboxArrows();
}

/** Zooms around the finger, so the point under it stays under it. */
function moveLightboxZoom(img, zoom, scale, px, py) {
  const view = lightboxView(img);
  const next = Math.min(LB_ZOOM_MAX, Math.max(LB_ZOOM_MIN, scale));
  const ox = (px - view.cx - zoom.x) / zoom.scale;
  const oy = (py - view.cy - zoom.y) / zoom.scale;
  zoom.scale = next;
  zoom.x = px - view.cx - ox * next;
  zoom.y = py - view.cy - oy * next;
  clampLightboxZoom(img, zoom);
}

function fingerSpan(touches) {
  const a = touches[0];
  const b = touches[1];
  return {
    dist: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) || 1,
    x: (a.clientX + b.clientX) / 2,
    y: (a.clientY + b.clientY) / 2,
  };
}

// Pinch and a double tap zoom the photo. One finger pans while it is zoomed.
// At the normal size a sideways drag still changes photos, and a pull down still closes.
(() => {
  const el = $("lightbox");
  let lastTap = null;
  let pinch = null;
  let ignoreClick = false;
  let fromMouse = false;
  const currentItem = () => lightbox?.items[lightbox.index] ?? null;

  const beginPinch = (touches) => {
    const photo = lightboxPhoto();
    const item = currentItem();
    if (!photo || !item) return;
    if (lbDrag) {
      lbDrag = null;
      placeLightboxTrack(0, "none");
      paintLightboxDismiss(0, 0, false);
    }
    lastTap = null;
    photo.classList.remove("lb-zoom-anim");
    const zoom = lightboxZoomOf(item);
    const view = lightboxView(photo);
    const fingers = fingerSpan(touches);
    pinch = {
      dist: fingers.dist,
      scale: zoom.scale,
      ox: (fingers.x - view.cx - zoom.x) / zoom.scale,
      oy: (fingers.y - view.cy - zoom.y) / zoom.scale,
    };
    ignoreClick = true;
  };

  const applyPinch = (touches) => {
    const photo = lightboxPhoto();
    const item = currentItem();
    if (!pinch || !photo || !item) return;
    const fingers = fingerSpan(touches);
    const zoom = lightboxZoomOf(item);
    const view = lightboxView(photo);
    const scale = Math.min(LB_ZOOM_MAX, Math.max(LB_ZOOM_MIN, pinch.scale * (fingers.dist / pinch.dist)));
    zoom.scale = scale;
    zoom.x = fingers.x - view.cx - pinch.ox * scale;
    zoom.y = fingers.y - view.cy - pinch.oy * scale;
    clampLightboxZoom(photo, zoom);
    paintLightboxZoom(photo, zoom, false);
  };

  const release = (dx, dy, vx, vy, axis) => {
    if (!lightbox) return;
    if (axis) lbDragged = true;
    if (axis === "y") {
      const height = el.clientHeight || 1;
      if (lightboxShouldClose(dx, dy, vy, height)) flyLightboxOff(dx, dy, vy);
      else paintLightboxDismiss(0, 0, true);
      return;
    }
    if (axis !== "x" || lightbox.items.length < 2) {
      placeLightboxTrack(0, "none");
      return;
    }
    const width = layoutLightbox() || 1;
    const next = dx < 0 && (-dx / width > 0.3 || vx < -0.35) && vx <= 0.05;
    const prev = dx > 0 && (dx / width > 0.3 || vx > 0.35) && vx >= -0.05;
    if (next || prev) glideLightbox(next ? -width : width, () => commitLightbox(next ? 1 : -1));
    else glideLightbox(0, () => {});
  };

  const zoomAt = (x, y, scale) => {
    const photo = lightboxPhoto();
    const item = currentItem();
    if (!photo || !item) return;
    moveLightboxZoom(photo, lightboxZoomOf(item), scale, x, y);
    paintLightboxZoom(photo, item.zoom, true);
    ignoreClick = true;
  };

  const rememberTap = (touch) => {
    const now = touch.timeStamp ?? 0;
    if (lastTap && now - lastTap.t < 400 && Math.hypot(touch.x - lastTap.x, touch.y - lastTap.y) < 48) {
      lastTap = null;
      return true;
    }
    lastTap = { t: now, x: touch.x, y: touch.y };
    return false;
  };

  el.addEventListener("pointerdown", (event) => {
    fromMouse = event.pointerType === "mouse";
  });
  el.addEventListener("click", (event) => {
    if (lbDragged || ignoreClick) {
      lbDragged = false;
      ignoreClick = false;
      event.stopPropagation();
      return;
    }
    if (event.target.closest("button, a, .lb-bar")) return;
    if (event.target.tagName === "IMG" && lightbox) {
      if (fromMouse && event.detail === 2) {
        const scale = (currentItem()?.zoom?.scale ?? 1) > 1 ? 1 : 2;
        zoomAt(event.clientX, event.clientY, scale);
      }
      return;
    }
    closeLightbox();
  });
  el.addEventListener(
    "touchstart",
    (event) => {
      if (event.touches.length >= 2) {
        if (lbSettle) return;
        beginPinch(event.touches);
        event.preventDefault();
        return;
      }
      if (lbSettle || pinch) return;
      if (event.target.closest("button, a, .lb-bar")) return;
      lightboxPhoto()?.classList.remove("lb-zoom-anim");
      const t = event.touches[0];
      const zoom = currentItem()?.zoom;
      lbDrag = {
        x: t.clientX,
        y: t.clientY,
        dx: 0,
        dy: 0,
        lastX: t.clientX,
        lastY: t.clientY,
        lastT: event.timeStamp,
        vx: 0,
        vy: 0,
        axis: "",
        panning: (zoom?.scale ?? 1) > 1,
        originX: zoom?.x ?? 0,
        originY: zoom?.y ?? 0,
      };
    },
    { passive: false },
  );
  el.addEventListener(
    "touchmove",
    (event) => {
      if (event.touches.length >= 2) {
        if (!pinch && !lbSettle) beginPinch(event.touches);
        event.preventDefault();
        applyPinch(event.touches);
        return;
      }
      if (!lbDrag || !lightbox || event.touches.length !== 1) return;
      const t = event.touches[0];
      const state = lbDrag;
      state.dx = t.clientX - state.x;
      state.dy = t.clientY - state.y;
      const dt = Math.max(1, event.timeStamp - state.lastT);
      state.vx = state.vx * 0.4 + ((t.clientX - state.lastX) / dt) * 0.6;
      state.vy = state.vy * 0.4 + ((t.clientY - state.lastY) / dt) * 0.6;
      state.lastX = t.clientX;
      state.lastY = t.clientY;
      state.lastT = event.timeStamp;
      if (state.panning) {
        if (Math.hypot(state.dx, state.dy) < 1) return;
        event.preventDefault();
        const photo = lightboxPhoto();
        const item = currentItem();
        if (!photo || !item) return;
        const zoom = lightboxZoomOf(item);
        zoom.x = state.originX + state.dx;
        zoom.y = state.originY + state.dy;
        clampLightboxZoom(photo, zoom);
        paintLightboxZoom(photo, zoom, false);
        return;
      }
      if (!state.axis) {
        if (Math.abs(state.dx) < 10 && Math.abs(state.dy) < 10) return;
        state.axis = Math.abs(state.dx) > Math.abs(state.dy) ? "x" : "y";
      }
      if (state.axis === "y") {
        event.preventDefault();
        paintLightboxDismiss(state.dx, state.dy, false);
        return;
      }
      if (state.axis === "x" && lightbox.items.length > 1) {
        event.preventDefault();
        placeLightboxTrack(state.dx, "none");
      }
    },
    { passive: false },
  );
  const finish = (event) => {
    if (pinch) {
      if (event.touches.length >= 2) return;
      if (event.touches.length === 1) {
        const t = event.touches[0];
        const zoom = currentItem()?.zoom;
        pinch = null;
        lbDrag = {
          x: t.clientX,
          y: t.clientY,
          dx: 0,
          dy: 0,
          lastX: t.clientX,
          lastY: t.clientY,
          lastT: event.timeStamp,
          vx: 0,
          vy: 0,
          axis: "",
          panning: (zoom?.scale ?? 1) > 1,
          originX: zoom?.x ?? 0,
          originY: zoom?.y ?? 0,
        };
        return;
      }
      pinch = null;
      const photo = lightboxPhoto();
      const item = currentItem();
      if (photo && item?.zoom && item.zoom.scale < 1.04) {
        item.zoom.scale = 1;
        item.zoom.x = 0;
        item.zoom.y = 0;
        paintLightboxZoom(photo, item.zoom, true);
      }
      ignoreClick = true;
      return;
    }
    if (!lbDrag) return;
    const state = lbDrag;
    lbDrag = null;
    const moved = Math.hypot(state.dx, state.dy);
    if (state.panning) {
      if (moved < 10 && event.target.tagName === "IMG") {
        const photo = lightboxPhoto();
        const item = currentItem();
        if (photo && item) {
          const zoom = lightboxZoomOf(item);
          zoom.x = state.originX;
          zoom.y = state.originY;
          paintLightboxZoom(photo, zoom, false);
        }
        const t = event.changedTouches[0];
        if (t && rememberTap({ timeStamp: event.timeStamp, x: t.clientX, y: t.clientY })) zoomAt(t.clientX, t.clientY, 1);
      } else ignoreClick = true;
      return;
    }
    if (event.changedTouches.length !== 1 && !state.axis) return;
    if (!state.axis && moved < 10 && event.target.tagName === "IMG") {
      const t = event.changedTouches[0];
      if (t && rememberTap({ timeStamp: event.timeStamp, x: t.clientX, y: t.clientY })) {
        zoomAt(t.clientX, t.clientY, 2);
        return;
      }
    }
    release(state.dx, state.dy, state.vx, state.vy, state.axis);
  };
  el.addEventListener("touchend", finish);
  el.addEventListener("touchcancel", finish);
  for (const name of ["gesturestart", "gesturechange"]) {
    el.addEventListener(name, (event) => event.preventDefault());
  }
  addEventListener("resize", () => {
    if (!lightbox || lbSettle || lbDrag || pinch) return;
    const photo = lightboxPhoto();
    const item = currentItem();
    if (photo && item?.zoom) {
      clampLightboxZoom(photo, item.zoom);
      paintLightboxZoom(photo, item.zoom, false);
    }
    placeLightboxTrack(0, "none");
    placeLightboxArrows();
  });
})();

/* ---------- Global Event Delegation & Gestures ---------- */

let touchTap = false;
$("app").addEventListener("pointerdown", (event) => {
  touchTap = event.pointerType === "touch";
});

// Keep the composer focused during touch interactions with its pickers.
$("app").addEventListener("mousedown", (event) => {
  if (!touchTap || !document.activeElement?.matches(".box textarea")) return;
  const target = event.target;
  if (
    target.closest("[data-model], .effort-pill, .effort-card") ||
    (kind === "model" && target.closest("#model-sheet, #scrim") && !target.closest("input"))
  ) {
    event.preventDefault();
  }
});

$("app").addEventListener("click", (event) => {
  const button = event.target.closest("button");
  if (button && !button.disabled) {
    if (button.dataset.do === "speech-seek") {
      const box = button.getBoundingClientRect();
      const ratio = box.width ? (event.clientX - box.left) / box.width : 0;
      button.dataset.at = String(Math.min(1, Math.max(0, ratio)));
    }
    for (const [name, value] of Object.entries(button.dataset)) {
      if (TAPS[name]) return void TAPS[name](value, button);
    }
  }
  if (event.target.closest("a")) return;
  // Tap on user bubble toggles its timestamp + copy action row.
  const bubble = event.target.closest("[data-me-bubble]");
  if (bubble) bubble.closest(".me")?.classList.toggle("show-meta");
});

$("scrim").onclick = () => {
  if (isDialogOpen()) return;
  if (kind) closeAll();
  else if (isBtwOpen()) collapseBtw();
};

addEventListener("keydown", (event) => {
  if (document.querySelector(".effort-card:popover-open")) return;
  if (isLightboxOpen()) {
    if (event.key === "Escape") closeLightbox();
    else if (event.key === "ArrowLeft") stepLightbox(-1);
    else if (event.key === "ArrowRight") stepLightbox(1);
    return;
  }
  if (isDialogOpen()) return;
  if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
    const place = event.target.closest?.(".box")?.id ?? event.target.closest?.("#ideabox")?.id;
    if (place === "ideabox") void keepIdea();
    else if (place) void send(place);
  } else if (event.key === "Escape") {
    if (kind) closeAll();
    else if (isBtwOpen()) collapseBtw();
    else if (S.open || history.state?.ideas) back();
    else if (!$("ideas-page").hidden) TAPS.tab(S.tab);
  }
});

document.addEventListener(
  "error",
  ({ target }) => {
    if (target.tagName === "VIDEO" || target.tagName === "AUDIO") {
      const wrap = target.closest(".ai-media, .me-media");
      if (!wrap) return;
      const name = target.dataset.mediaName || "Media";
      const ic = target.tagName === "VIDEO" ? "film" : "music";
      const fallback = document.createElement("button");
      fallback.type = "button";
      fallback.className = "me-file tap";
      if (target.dataset.mediaPath) {
        fallback.dataset.openFile = target.dataset.mediaPath;
      } else if (target.dataset.mediaAtt) {
        fallback.dataset.openAttachment = target.dataset.mediaAtt;
        fallback.dataset.fileName = name;
        fallback.dataset.fileMime = target.dataset.mediaMime || "";
      }
      fallback.innerHTML = `${icon(ic, 15)}<span class="cut">Open ${esc(name)}</span>${icon("external-link", 13)}`;
      wrap.replaceWith(fallback);
      return;
    }
    if (target.tagName !== "IMG") return;
    if (target.closest("#lightbox") && lightbox) {
      const src = target.getAttribute("src");
      let currentFailed = false;
      for (const item of lightbox.items) {
        if (item.src !== src || item.failed) continue;
        item.failed = true;
        if (item === lightbox.items[lightbox.index]) currentFailed = true;
      }
      if (currentFailed && !lbDrag && !lbSettle) renderLightbox();
      return;
    }
    const src = target.getAttribute("src");
    if (!src) return;
    let updated = false;
    for (const [key, entry] of pictures) {
      if (entry?.url && entry.url === src) {
        pictures.set(key, { ...entry, url: "", state: "error", expiresAt: 0 });
        updated = true;
      }
    }
    if (updated) {
      picturesVersion++;
      changed();
    }
  },
  true,
);

// Home swipe actions + long press
const homeRowGestures = setupRowGestures({
  container: $("group"),
  scrollContainer: $("list"),
  rightWidth: 84,
  enableRight: true,
  // A drag to the left archives the row: no buttons stay open behind it.
  fullSwipe: true,
  canArchive(row) {
    const thread = shell.threads.get(row.dataset.rowId);
    if (thread && model.group(thread) === "working") {
      toast("This chat is still running. Stop it first.");
      return false;
    }
    return true;
  },
  onFullLeft: (row) => toggleArchiveThread(row.dataset.rowId, false),
  onRight: (row) => toggleUnreadThread(row.dataset.rowId, false),
  onLongPress: (row) => {
    const id = row.dataset.rowId;
    if (!id) return;
    openThreadMenu(id);
  },
});

// Swipe back from anywhere on the chat
setupEdgeBack({
  app: $("app"),
  home: $("home"),
  thread: $("thread"),
  shade: $("edge-shade"),
  under: $("swipe-under"),
  canArchive() {
    const thread = shell.threads.get(S.open);
    if (!thread || model.group(thread) === "working") return false;
    const archived = model.isArchived(thread);
    fill($("swipe-under").querySelector(".swipe-under-word"), `${icon(archived ? "archive-restore" : "archive", 20)}<span>${archived ? "Restore" : "Archive"}</span>`);
    return true;
  },
  onArchive(settle) {
    const id = S.open;
    swipeBack(settle);
    toggleArchiveThread(id, false);
  },
  canStart: () => !!S.open && !kind && !isBtwOpen() && !isDialogOpen() && !isLightboxOpen() && !document.documentElement.classList.contains("typing"),
  onComplete: swipeBack,
  reducedMotion,
});

/* ---------- Viewport & Keyboard Handling ---------- */

// When the keyboard opens, iOS pans the page up to the focused box, and reports the pan and the new height in
// separate events, often hundreds of milliseconds late. Laid out from such a stale pair, the app sat too high for
// about a second: the bar went off the screen and the box stood at the top with empty space under it. So the page is
// panned back to the top, and the app follows the visible part on every frame while the keyboard moves.
const view = window.visualViewport;
/** The visible height without a keyboard, so that a keyboard is told apart from a shorter browser bar. */
let roomy = 0;
let laid = "";
let keyboardDrop = [];
let dismissUntil = 0;

// A tap on Send blurs the field before Safari reports the larger viewport.
function followDismissal() {
  if (!view || editing() || !document.documentElement.classList.contains("typing")) return;
  dismissUntil = performance.now() + 400;
  fit();
  follow();
}
function editing() {
  const element = document.activeElement;
  return !!element && (element.isContentEditable || /^(TEXTAREA|INPUT|SELECT)$/.test(element.tagName));
}
function fit() {
  if (!view || view.scale > 1.01) return;
  if (!editing() || view.height > roomy) roomy = Math.max(view.height, innerHeight * 0.6);
  const obscured = Math.max(roomy, innerHeight) - view.height > 120;
  if (!obscured || editing()) dismissUntil = 0;
  const typing = obscured && performance.now() >= dismissUntil;
  // Without a keyboard nothing can pan, and in a Safari tab the page scrolls on its own for pull-to-refresh.
  if (typing && (view.offsetTop > 0.5 || scrollY > 0.5)) scrollTo(0, 0);
  // In a Home Screen app iOS can report the visible part short by the status bar, which left an empty band under
  // the tabs. Without a keyboard nothing covers the page, so it takes the whole window.
  const height = Math.round(typing ? view.height : Math.max(view.height, innerHeight, document.documentElement.clientHeight));
  const top = typing ? Math.max(0, Math.round(view.offsetTop)) : 0;
  const now = `${height} ${top} ${typing}`;
  if (now === laid) return;
  // iOS can report the entire keyboard dismissal in a single resize.
  const closing = !typing && document.documentElement.classList.contains("typing");
  const stack = closing && main && !reducedMotion.matches ? $("stack") : null;
  const oldTop = stack?.offsetTop;
  const card = document.querySelector(".effort-card:popover-open");
  if (card) requestAnimationFrame(() => card.isConnected && placeEffort(card));
  const oldScroll = stack && main.stick ? main.element.scrollTop : 0;
  if (typing || closing) {
    for (const animation of keyboardDrop) animation.cancel();
    keyboardDrop = [];
  }
  laid = now;
  document.documentElement.style.setProperty("--vvh", `${height}px`);
  $("app").style.top = top ? `${top}px` : "";
  document.documentElement.classList.toggle("typing", typing);
  measureStack();
  for (const talk of [main, side]) if (talk?.stick && talk.sendFrame === undefined) talk.element.scrollTop = talk.element.scrollHeight;
  if (stack) {
    const drop = (element, distance) => {
      if (distance < 1) return;
      const frames = [{ transform: `translateY(-${distance}px)` }, { transform: "translateY(0)" }];
      keyboardDrop.push(element.animate(frames, { duration: 300, easing: "cubic-bezier(0.25, 0.1, 0.25, 1)" }));
    };
    drop(stack, stack.offsetTop - oldTop);
    // Short conversations can reach the top before the composer finishes moving.
    drop(main.element, oldScroll - main.element.scrollTop);
  }
}
/** Follows the visible part on each frame until it has stood still for a while, as the keyboard comes or goes. */
let following = 0;
let still = 0;
function follow() {
  still = 0;
  if (following) return;
  const step = (now) => {
    const before = laid;
    fit();
    still = laid === before ? still + 1 : 0;
    // About half a second without a change: the keyboard and the pan have settled.
    following = still < 30 || now < dismissUntil ? requestAnimationFrame(step) : 0;
  };
  following = requestAnimationFrame(step);
}
view?.addEventListener("resize", () => (fit(), follow()));
view?.addEventListener("scroll", () => (fit(), follow()));
window.addEventListener("scroll", () => editing() && (fit(), follow()), { passive: true });
document.addEventListener("focusin", follow);
document.addEventListener("focusout", follow);
window.addEventListener("orientationchange", () => ((roomy = 0), follow()));
window.addEventListener("pageshow", fit);
fit();

/* ---------- Pull to Reload in the Home Screen App ---------- */

// Safari reloads a tab when it is pulled down, but a page opened from the Home Screen has no such gesture. There the
// list and the chat reload the page when they are pulled down past their top by PULL points and let go. The pull is
// read from the finger, not from the scroller's bounce: iOS doesn't bounce a list that is shorter than the screen.
// The page is served with no-cache, so the reload fetches the newest version.
const PULL = 72;
const homeScreen = matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
function setupPullReload(scroller) {
  const sign = document.createElement("div");
  sign.className = "pull-sign";
  sign.setAttribute("aria-hidden", "true");
  sign.innerHTML = icon("refresh-cw", 16);
  scroller.parentElement.append(sign);
  let from = null;
  let pulled = 0;
  let armed = false;
  const show = () => {
    const part = Math.min(1, pulled / PULL);
    sign.style.opacity = from === null && !armed ? 0 : part;
    sign.style.transform = `translateY(${Math.min(pulled, PULL) * 0.6}px) rotate(${part * 270}deg)`;
    const ready = from !== null && pulled >= PULL;
    if (ready !== armed) {
      armed = ready;
      sign.classList.toggle("ready", armed);
    }
  };
  scroller.addEventListener(
    "touchstart",
    (event) => {
      from = scroller.scrollTop <= 0 && event.touches.length === 1 ? event.touches[0].clientY : null;
      pulled = 0;
    },
    { passive: true },
  );
  scroller.addEventListener(
    "touchmove",
    (event) => {
      if (from === null) return;
      if (scroller.scrollTop > 0) return ((from = null), (pulled = 0), show());
      pulled = Math.max(0, (event.touches[0].clientY - from) * 0.6, -scroller.scrollTop);
      show();
    },
    { passive: true },
  );
  const end = () => {
    const go = armed && !kind && !isDialogOpen();
    from = null;
    if (!go) return ((pulled = 0), (armed = false), sign.classList.remove("ready"), show());
    sign.classList.add("busy");
    sign.style.opacity = 1;
    location.reload();
  };
  scroller.addEventListener("touchend", end, { passive: true });
  scroller.addEventListener("touchcancel", () => ((from = null), (pulled = 0), (armed = false), show()), { passive: true });
}
if (homeScreen) for (const id of ["list", "talk"]) setupPullReload($(id));

/* ---------- Connection & Offline Pill ---------- */

async function readBarColors() {
  try {
    barColors = (await net.ask("slop.barColors", {})) ?? {};
    try {
      window.slopLook(await net.ask("slop.look", {}));
    } catch {
      // An older window has colors for the projects and no look.
    }
    changed();
  } catch {
    // Older servers only supply project icons.
  }
}

let lostAt;
let reconnectTimer;
function judge() {
  const breaks = !net.connected && (lostAt === undefined || Date.now() - lostAt < 1500);
  const now = breaks ? "weak" : net.strength();
  if (now === strength) return;
  strength = now;
  changed();
}

const net = new Net({
  up() {
    const wasLost = lostAt !== undefined;
    lostAt = undefined;
    void prepareAlerts();
    // Retry any photos that failed while disconnected or with expired URLs.
    let cleared = false;
    for (const [key, entry] of pictures) {
      if (entry?.state === "error") {
        pictures.delete(key);
        cleared = true;
      }
    }
    if (cleared) picturesVersion++;
    void readDesktop(false);
    void readBarColors();
    const pill = $("offline");
    if (wasLost && pill.classList.contains("on")) {
      pill.classList.add("ok");
      pill.innerHTML = `<i class="off-dot"></i><span>Connected</span>`;
      clearTimeout(reconnectTimer);
      reconnectTimer = setTimeout(() => {
        pill.classList.remove("on", "ok");
      }, 1200);
    } else {
      pill.classList.remove("on", "ok");
    }
    net.follow("orchestration.subscribeShell", {}, (item) => {
      shell.apply(item);
      updateBadge();
      changed();
    });
    net.follow("subscribeServerConfig", {}, (item) => {
      configure(item);
      changed();
    });
    net.ask("projects.ensureScratch", {}).then(
      ({ projectId }) => {
        laptop = projectId;
        changed();
      },
      () => {},
    );
    main?.follow();
    side?.follow();
  },
  down() {
    limitsSeen = undefined;
    lostAt ??= Date.now();
    setTimeout(offline, 1500);
  },
  out() {
    stopSpeech();
    recentTalks.clear();
    door();
  },
});

function offline() {
  if (net.connected || lostAt === undefined) return;
  const pill = $("offline");
  pill.classList.remove("ok");
  const long = Date.now() - lostAt > 8000;
  pill.innerHTML = `<i class="off-dot"></i><span>${long ? "No connection · Laptop asleep?" : "Offline · Reconnecting…"}</span>`;
  pill.classList.add("on");
}

function configure(item) {
  if (item.type === "snapshot" || item.type === "compactSnapshot") {
    config.settings = item.config.settings ?? {};
    config.providers = item.config.providers ?? config.providers;
    config.environment = item.config.environment?.environmentId ?? "";
  } else if (item.type === "settingsUpdated") config.settings = item.payload.settings;
  else if (["providerStatuses", "providersUpdated"].includes(item.type) && item.payload.providers) {
    config.providers = item.payload.providers;
  }
}

setInterval(() => {
  if (document.hidden) return;
  tick();
  if (net.connected && (desktop?.busy || desktop?.available === false)) void readDesktop(false);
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
  lastBadge = undefined;
  updateBadge();
  void clearThreadNotice(S.open);
  net.wake();
  if (net.connected) {
    void readBarColors();
    if (hasPush && subscribed !== (!S.alertsOff && Notification.permission === "granted")) void prepareAlerts();
  }
  if (S.open) keepLimits(chosen(S.open)?.instanceId);
};
document.addEventListener("visibilitychange", wake);
addEventListener("pageshow", (event) => event.persisted && wake());
addEventListener("online", wake);

/* ---------- Pairing Door (#door) ---------- */

function door(problem) {
  const element = $("door");
  element.hidden = false;
  const mark = oldPhone() ? `<img class="door-icon" src="/phone/icon-180.png" alt="">` : mascot("lock", 148);
  element.innerHTML = `${mark}
    <h1>Slop Factory</h1>
    <p class="door-sub">Connect this phone</p>
    <div class="door-steps">
      <div class="door-step"><b>1</b><span>Open Settings on your laptop</span></div>
      <div class="door-step"><b>2</b><span>Click <strong>Connect iPhone</strong></span></div>
      <div class="door-step"><b>3</b><span>Enter the 12-character code below</span></div>
    </div>
    <input aria-label="Pairing code" placeholder="XXXX-XXXX-XXXX" autocomplete="one-time-code" autocapitalize="characters" autocorrect="off" spellcheck="false" enterkeyhint="go">
    <button type="submit" class="door-go tap">Connect</button>
    <p class="bad" role="alert">${esc(problem ?? "")}</p>`;
}

async function signIn(code) {
  try {
    const answer = await fetch("/api/auth/browser-session", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ credential: code }),
    });
    if (answer.ok) return "";
    if (answer.status === 401) return "This code does not work. Codes work once for five minutes.";
    return "Could not sign in. Try again.";
  } catch {
    return "No connection. Is your laptop awake with Slop Factory open?";
  }
}

const codeIn = (text) => (/token=([^&\s]+)/.exec(text)?.[1] ?? text).trim();
$("door").onsubmit = async (event) => {
  event.preventDefault();
  const input = $("door").querySelector("input");
  const button = $("door").querySelector(".door-go");
  const code = codeIn(input.value);
  if (!code) return input.focus();
  button.disabled = true;
  button.textContent = "Connecting…";
  const problem = await signIn(code);
  button.disabled = false;
  button.textContent = "Connect";
  $("door").querySelector(".bad").textContent = problem;
  if (problem) {
    input.classList.remove("shake");
    void input.offsetWidth;
    input.classList.add("shake");
    return;
  }
  input.blur();
  $("door").hidden = true;
  net.start();
};

/* ---------- Boot ---------- */

async function begin() {
  const params = new URLSearchParams(location.search);
  const fromQuery = params.get("thread");
  const openUsage = params.get("usage") === "1";
  const place = fromQuery || history.state?.thread;
  const code = location.pathname === "/pair" ? codeIn(location.hash) : "";
  history.replaceState(null, "", "/");
  fill($("chat-options"), icon("ellipsis", 24));
  fill($("new-thread"), icon("square-pen", 22));
  home();
  $("startup").remove();
  const problem = code ? await signIn(code) : "";
  const session = await fetch("/api/auth/session", { cache: "no-store" })
    .then((answer) => answer.json())
    .catch(() => undefined);
  if (session?.authenticated === false) return door(problem);
  if (place) openThread(place);
  else if (openUsage) sheet("usage", true);
  net.start();
}
void begin();
