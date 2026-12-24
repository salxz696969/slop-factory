// Signing in, taking a look at the screen, and small moves in the app that all steps share.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import {
  clean,
  cleaner,
  cleanScreen,
  differences,
  events,
  lineDiff,
  picture,
  requests,
} from "./compare.mjs";
import { root, sleep } from "./stage.mjs";

export async function signIn(it) {
  await it.page.goto(`/pair#token=${it.server.code}`);
  await it.page.locator("[contenteditable=true]").first().waitFor({ timeout: 60_000 });
}

/** Differences that are on every screen, so they are named once in DIFFERENCES.md and not again. */
const KNOWN = [
  /button "Attach files( or a secret)?"/,
  /button "Start voice input"/,
  /(Codex|Claude): (No limits reported|This account has no subscription limits)/,
];
const shots = NodePath.join(root, "shots");
export function tools(it, page = it.page) {
  const composer = page.locator("[contenteditable=true]").first();
  it.looks ??= [];
  const self = {
    sleep,
    composer,
    /** Waits until the text on screen stays the same for a moment. */
    async settle(quiet = 500, limit = 6000) {
      let last = "";
      let since = Date.now();
      for (const end = Date.now() + limit; Date.now() < end; await sleep(100)) {
        const now = cleanScreen(await page.locator("body").innerText());
        if (now !== last) [last, since] = [now, Date.now()];
        else if (Date.now() - since >= quiet) return;
      }
    },
    /** Remembers the screen under a name, to compare it with the other side. */
    async look(name, { still = true, list = false } = {}) {
      if (still) await self.settle();
      NodeFS.mkdirSync(shots, { recursive: true });
      const file = NodePath.join(shots, `${name}-${it.side}.png`);
      await page.screenshot({ path: file, animations: "disabled", caret: "hide" });
      let text = await page.locator("body").ariaSnapshot();
      // Scripts that run at the same time change each other's list of threads.
      if (!list) text = text.replace(/^- navigation "Threads":\n(  .*\n)*/gm, "");
      it.looks.push({ name, file, list, text: cleanScreen(cleaner(it.side)(text)) });
    },
    /** Opens a thread of the list on the left by its title. */
    async openThread(title) {
      await self.threads.getByText(title, { exact: true }).first().click();
    },
    /** A new window asks which project it is for. */
    async openProject(name) {
      const tabs = page.getByRole("banner", { name: "Projects in this window" });
      const choice = page.getByRole("main").getByText(name, { exact: true });
      const tab = tabs.getByRole("button", { name, exact: true });
      await choice.or(tab).first().click();
      await composer.waitFor();
      await self.settle();
    },
    /** Remembers the open thread, to compare its stored events with the other side. */
    store(name) {
      const id = /[0-9a-f-]{36}$/.exec(new URL(page.url()).pathname)?.[0];
      (it.stored ??= new Map()).set(name, id);
    },
    /** Waits until no reply is running in the open thread. */
    async done(limit = 20_000) {
      await sleep(600);
      await page
        .getByRole("button", { name: /^(Stop|Interrupt)/ })
        .first()
        .waitFor({ state: "hidden", timeout: limit });
      await self.settle();
    },
    threads: page.getByRole("navigation", { name: "Threads" }),
    async newThread() {
      await self.threads.getByRole("button", { name: "New thread" }).first().click();
      await page.waitForTimeout(300);
    },
    async pickModel(name) {
      await page
        .getByRole("button", { name: /(Luna|Sol|Sonnet|Opus|Fable|Haiku).*(Low|Medium|High|Max)/ })
        .first()
        .click();
      await page.waitForTimeout(400);
      await page
        .getByRole("option", { name })
        .or(page.getByRole("menuitem", { name }))
        .first()
        .click();
      await page.waitForTimeout(300);
    },
    async send(text) {
      await composer.click();
      await composer.pressSequentially(text, { delay: 3 });
      await page.keyboard.press("Enter");
    },
  };
  return self;
}

/** What differs between the looks both sides took since the last time. */
export async function report(stage) {
  const [ts, rs] = [stage.sides.ts, stage.sides.rs];
  const out = [];
  const page = (stage.paper ??= await stage.browser.newPage());
  for (const look of ts.looks) {
    const other = rs.looks.find((entry) => entry.name === look.name);
    if (!other) {
      out.push(`## ${look.name}: Rust did not get here`);
      continue;
    }
    const lines = lineDiff(look.text, other.text).filter(
      (line) => !KNOWN.some((known) => known.test(line)),
    );
    const seen = await picture(
      page,
      look.file,
      other.file,
      NodePath.join(shots, `${look.name}.png`),
      look.list ? 0 : 258,
    );
    out.push(
      `## ${look.name}: ${lines.length ? `${lines.length} lines differ` : "same text"}, ${seen.changed ? `${seen.changed} pixels differ in ${seen.box.join(",")}` : "same picture"}`,
      ...lines,
    );
  }
  for (const look of rs.looks)
    if (!ts.looks.some((entry) => entry.name === look.name))
      out.push(`## ${look.name}: TypeScript did not get here`);
  for (const [name, threadId] of ts.stored ?? []) {
    const other = rs.stored?.get(name);
    if (!other) {
      out.push(`## stored ${name}: Rust did not get here`);
      continue;
    }
    // The order in which the parts of one answer are stored differs from run to run.
    const lines = (it, id) =>
      clean(it.side, events(it.data, id)).map((event) => JSON.stringify(event));
    const [a, b] = [lines(ts, threadId), lines(rs, other)];
    const kinds = (list) => list.map((line) => JSON.parse(line).type).join("\n");
    const order = lineDiff(kinds(a), kinds(b));
    out.push(
      `## stored ${name}: ${a.length} and ${b.length} events, ${order.length} of another kind`,
      ...order.slice(0, 30),
    );
    const left = b.map((line) => JSON.parse(line));
    const seen = new Set();
    for (const event of a.map((line) => JSON.parse(line))) {
      const index = left.findIndex((one) => one.type === event.type);
      if (index === -1) continue;
      const [match] = left.splice(index, 1);
      for (const { path, ts, rs } of differences(event, match)) {
        const text = [ts, rs].map((value) => JSON.stringify(value)?.slice(0, 200));
        const key = `${event.type}${path}`;
        if (text.every((value) => /ID\d+|TIME/.test(value ?? "")) || seen.has(key)) continue;
        seen.add(key);
        if (seen.size <= 40) out.push(`    ${key}: ${text.join(" | ")}`);
      }
    }
  }
  for (const it of [ts, rs]) {
    it.looks = [];
    it.stored = undefined;
  }
  return out;
}

/** Questions of the app that were refused, were not answered, or got another answer. */
export function answersReport(stage) {
  const byTag = (it) => {
    const tags = new Map();
    for (const request of requests(it.frames)) {
      const key = `${request.tag} ${JSON.stringify(clean(it.side, request.payload)).replaceAll(/ID\d+/g, "ID").slice(0, 160)}`;
      tags.set(key, request);
    }
    it.frames.length = 0;
    return tags;
  };
  const [ts, rs] = [byTag(stage.sides.ts), byTag(stage.sides.rs)];
  const out = [];
  for (const key of new Set([...ts.keys(), ...rs.keys()])) {
    const [a, b] = [ts.get(key), rs.get(key)];
    if (!a || !b) {
      out.push(`asked only in ${a ? "TypeScript" : "Rust"}: ${key}`);
      continue;
    }
    const stream = a.values.length > 0 || b.values.length > 0;
    const shape = (side, request) =>
      clean(side, stream ? { first: request.values[0], end: request.exit } : request.exit);
    const found = differences(shape("ts", a), shape("rs", b));
    if (found.length)
      out.push(
        `${key}: ${found.length} differences`,
        ...found
          .slice(0, 12)
          .map(
            ({ path, ts, rs }) =>
              `    ${path}: ${JSON.stringify(ts)?.slice(0, 160)} | ${JSON.stringify(rs)?.slice(0, 160)}`,
          ),
      );
  }
  return out;
}
