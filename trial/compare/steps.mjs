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
  tables,
} from "./compare.mjs";
import { root, second, SIDES, sleep } from "./stage.mjs";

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
// The mark of a server that runs from its source, and the paper clip that also offers a folder.
const ELECTRON = [/text: Dev$/, /button "Attach( files or a secret)?"/];
const known = second === "rs" ? KNOWN : ELECTRON;
const NAME = SIDES[second].name;
/** What threads of other steps, which run at the same time, put on the screen. */
const NOISE = [
  /button "[^"]* is overloaded"$/,
  /text: "(Done|Failed|Stopped|Needs approval|Needs your input): /,
  /button "[\w-]+( \d+ needs? your input)?"(: [\w-]+ \d+)?$/,
];
const shots = NodePath.join(root, "shots");
export function tools(it, page = it.page) {
  it.looks ??= [];
  const self = {
    sleep,
    // Made anew each time, because the Electron window is another one after a restart.
    get composer() {
      return page.locator("[contenteditable=true]").first();
    },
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
      const more = self.threads.getByRole("button", { name: /^Show \d+ more/ });
      // After a reload the list comes a moment later than the rest.
      await more
        .or(self.threads.getByText(title, { exact: true }))
        .first()
        .waitFor();
      while (await more.count()) await more.first().click();
      await self.threads.getByText(title, { exact: true }).first().click();
      await self.settle();
    },
    /** A new window asks which project it is for. */
    async openProject(name) {
      const tabs = page.getByRole("banner", { name: "Projects in this window" });
      const choice = page.getByRole("main").getByText(name, { exact: true });
      const tab = tabs.getByRole("button", { name, exact: true });
      await choice.or(tab).first().click();
      await self.composer.waitFor();
      await self.settle();
    },
    /** Remembers the open thread, to compare its stored events with the other side. */
    store(name) {
      const id = /[0-9a-f-]{36}$/.exec(page.url().replace(/\?.*$/, ""))?.[0];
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
    get threads() {
      return page.getByRole("navigation", { name: "Threads" });
    },
    async reload() {
      await page.reload();
      await page
        .locator("[contenteditable=true], [role=dialog]")
        .first()
        .waitFor({ timeout: 45_000 });
    },
    async newThread() {
      await self.threads.getByRole("button", { name: "New thread" }).first().click();
      await page.waitForTimeout(300);
    },
    async pickModel(provider, model) {
      const main = page.getByRole("main");
      await main
        .getByRole("button", { name: /, (Low|Medium|High|Max|Extra high)$/ })
        .first()
        .click();
      await page
        .getByRole("toolbar", { name: "Providers" })
        .getByRole("button", { name: provider, exact: true })
        .click();
      await page.getByRole("option", { name: model }).first().click();
      await page.keyboard.press("Escape");
      await sleep(300);
    },
    async send(text) {
      await self.composer.click();
      await self.composer.pressSequentially(text, { delay: 3 });
      // After a restart the app keeps the text until it is connected again, and says so.
      const refused = page.getByText("Not connected: message not sent");
      for (let tries = 0; tries < 20; tries += 1) {
        await page.keyboard.press("Enter");
        await sleep(600);
        if (!(await refused.count())) return;
        await page.getByRole("button", { name: "Dismiss notification" }).first().click();
        await sleep(1000);
        await self.composer.click();
      }
      throw new Error("the message could not be sent");
    },
  };
  return self;
}

/** What differs between the looks both sides took since the last time. */
export async function report(stage) {
  const [ts, rs] = [stage.sides.ts, stage.sides[second]];
  const out = [];
  const page = (stage.paper ??= await stage.browser.newPage());
  for (const look of ts.looks) {
    const other = rs.looks.find((entry) => entry.name === look.name);
    if (!other) {
      out.push(`## ${look.name}: ${NAME} did not get here`);
      continue;
    }
    const lines = lineDiff(look.text, other.text).filter(
      (line) =>
        !known.some((one) => one.test(line)) &&
        (look.list || !NOISE.some((noise) => noise.test(line))),
    );
    const seen = await picture(
      page,
      look.file,
      other.file,
      NodePath.join(shots, `${look.name}.png`),
      look.list ? 0 : 258,
    );
    // The bar at the bottom and the button for voice input, which are named once.
    const boxes = (seen.boxes ?? []).filter(
      ([x1, y1, x2, y2]) =>
        y1 < 866 &&
        !(second === "el" && x1 > 1390 && y2 < 40) &&
        !(x1 > 860 && x2 < 1370 && y2 - y1 < 45 && lines.length === 0),
    );
    out.push(
      `## ${look.name}: ${lines.length ? `${lines.length} lines differ` : "same text"}, ${boxes.length ? `picture differs in ${boxes.map((box) => box.join(",")).join(" and ")}` : "same picture"}`,
      ...lines.slice(0, 14),
      ...(lines.length > 14 ? [`  and ${lines.length - 14} more`] : []),
    );
  }
  for (const look of rs.looks)
    if (!ts.looks.some((entry) => entry.name === look.name))
      out.push(`## ${look.name}: TypeScript did not get here`);
  for (const [name, threadId] of ts.stored ?? []) {
    const other = rs.stored?.get(name);
    if (!other) {
      out.push(`## stored ${name}: ${NAME} did not get here`);
      continue;
    }
    const kinds = (it, id) => {
      const count = {};
      for (const { type } of events(it.data, id)) count[type] = (count[type] ?? 0) + 1;
      return count;
    };
    const [many, few] = [kinds(ts, threadId), kinds(rs, other)];
    out.push(
      `## stored ${name}`,
      `  events, TypeScript | ${NAME}: ${[...new Set([...Object.keys(many), ...Object.keys(few)])]
        .filter((type) => many[type] !== few[type])
        .map((type) => `${type} ${many[type] ?? 0} | ${few[type] ?? 0}`)
        .join(", ")}`,
    );
    // Rows of a table are matched by their kind, because the order of two parts can differ.
    const kindOf = (row) => {
      const {
        type,
        role,
        kind,
        ordinal = row.payload_json?.ordinalWithinScope,
      } = row.payload_json ?? {};
      return [type, role, kind, type ? undefined : ordinal]
        .filter((part) => part !== undefined)
        .join(" ");
    };
    const [a, b] = [clean("ts", tables(ts.data, threadId)), clean(second, tables(rs.data, other))];
    for (const table of new Set([...Object.keys(a), ...Object.keys(b)])) {
      const left = [...(b[table] ?? [])];
      const seen = new Set();
      for (const row of a[table] ?? []) {
        const index = left.findIndex((one) => kindOf(one) === kindOf(row));
        if (index === -1) {
          out.push(
            `    ${table}: only TypeScript has a row "${kindOf(row)}" ${JSON.stringify(row.payload_json ?? row).slice(0, 220)}`,
          );
          continue;
        }
        const [match] = left.splice(index, 1);
        for (const { path, ts, rs } of differences(row, match)) {
          const text = [ts, rs].map((value) => JSON.stringify(value)?.slice(0, 160));
          const key = `${table} ${kindOf(row)} ${path.replace(".payload_json", "")}`;
          if (text.every((value) => /ID\d+|TIME|scopes?:/.test(value ?? "")) || seen.has(key))
            continue;
          seen.add(key);
          out.push(`    ${key}: ${text.join(" | ")}`);
        }
      }
      for (const row of left)
        out.push(
          `    ${table}: only ${NAME} has a row "${kindOf(row)}" ${JSON.stringify(row.payload_json ?? row).slice(0, 220)}`,
        );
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
  const [ts, rs] = [byTag(stage.sides.ts), byTag(stage.sides[second])];
  const out = [];
  for (const key of new Set([...ts.keys(), ...rs.keys()])) {
    const [a, b] = [ts.get(key), rs.get(key)];
    if (!a || !b) {
      out.push(`asked only in ${a ? "TypeScript" : NAME}: ${key}`);
      continue;
    }
    const stream = a.values.length > 0 || b.values.length > 0;
    const shape = (side, request) =>
      clean(side, stream ? { first: request.values[0], end: request.exit } : request.exit);
    const found = differences(shape("ts", a), shape(second, b));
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
