// Compares what both servers gave: the text and pictures on screen, the WebSocket answers and the
// stored events. What must differ is left out here, and `README.md` lists it.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import { root, second, SIDES } from "./stage.mjs";

const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g;
// Made from a hash of other ids.
const HASHED = /(?<=:|%3A|%253A)(?!provider)[\w-]{22}(?=$|[:"%])/g;
const ID =
  /(?<=(?:provider-thread|provider-turn|provider-session|toolu|msg|rs|exec|patch|node|provider|effect|call)[:_-])[A-Za-z0-9]{20,24}\b/g;

/** Gives every id a number in the order they appear, and leaves out times, ports and folders. */
export function cleaner(side) {
  const names = new Map();
  const name = (id) => {
    if (!names.has(id)) names.set(id, `ID${names.size + 1}`);
    return names.get(id);
  };
  return (text) =>
    text
      .replaceAll(NodePath.join(root, side), "HOME")
      .replaceAll(/127\.0\.0\.1:\d+/g, "HOST")
      .replaceAll(/localhost:\d+/g, "HOST")
      .replaceAll(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)/g, "TIME")
      .replaceAll(/scratch\/\d{4}-\d\d-\d\d-[a-z0-9-]*/g, "scratch/FOLDER")
      .replaceAll(UUID, name)
      .replaceAll(ID, name)
      .replaceAll(HASHED, name);
}
/** The words on the screen that change with the clock or the load of the computer. */
export const cleanScreen = (text) =>
  text
    .replaceAll(
      /\b([\d.]+ ?(s|m|h|d|ms|min|sec|seconds?|minutes?|hours?)( ago)?|just now|now)(?![\w-])/g,
      "AGO",
    )
    .replaceAll(/\bAGO( AGO)+/g, "AGO")
    .replaceAll(/\b\d\d?:\d\d(:\d\d)?( ?[AP]M)?\b/g, "CLOCK")
    .replaceAll(/CPU \d+%/g, "CPU N%")
    .replaceAll(/[\d.]+ of [\d.]+ GB/g, "N of N GB")
    .replaceAll(/RAM[^\n]*?GB/g, "RAM");

export function clean(side, value) {
  const text = cleaner(side);
  const walk = (entry, key) => {
    if (typeof entry === "string") return text(entry);
    if (typeof entry === "number")
      return /(durationMs|estimated|At|AtMs|Ms|pid|port|sequence|Sequence|Bytes)$/.test(key ?? "")
        ? "N"
        : entry;
    if (Array.isArray(entry)) return entry.map((child) => walk(child));
    if (entry === null || typeof entry !== "object") return entry;
    return Object.fromEntries(
      Object.entries(entry)
        .toSorted(([a], [b]) => (a < b ? -1 : 1))
        .map(([name, child]) => [text(name), walk(child, name)]),
    );
  };
  return walk(value);
}

/** Every place where two values differ, with its path. */
export function differences(a, b, path = "", out = []) {
  if (a === b) return out;
  const both = (test) => test(a) && test(b);
  if (both(Array.isArray)) {
    for (let index = 0; index < Math.max(a.length, b.length); index += 1)
      differences(a[index], b[index], `${path}[${index}]`, out);
  } else if (both((value) => value && typeof value === "object" && !Array.isArray(value))) {
    for (const key of new Set([...Object.keys(a), ...Object.keys(b)]))
      differences(a[key], b[key], `${path}.${key}`, out);
  } else out.push({ path, ts: a, rs: b });
  return out;
}

/** Lines only one side has, in order, like `diff`. */
export function lineDiff(a, b) {
  const x = a.split("\n");
  const y = b.split("\n");
  const width = y.length + 1;
  const table = new Uint32Array((x.length + 1) * width);
  for (let i = x.length - 1; i >= 0; i -= 1)
    for (let j = y.length - 1; j >= 0; j -= 1)
      table[i * width + j] =
        x[i] === y[j]
          ? table[(i + 1) * width + j + 1] + 1
          : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
  const out = [];
  for (let i = 0, j = 0; i < x.length || j < y.length;) {
    if (i < x.length && j < y.length && x[i] === y[j]) [i, j] = [i + 1, j + 1];
    else if (
      j >= y.length ||
      (i < x.length && table[(i + 1) * width + j] >= table[i * width + j + 1])
    )
      out.push(`  only TypeScript: ${x[i++].trim()}`);
    else out.push(`${`  only ${SIDES[second].name}:`.padEnd(19)}${y[j++].trim()}`);
  }
  return out;
}

/** Compares two pictures in the browser, and writes one with both beside each other. */
export async function picture(page, a, b, target, from = 0) {
  const load = (file) => `data:image/png;base64,${NodeFS.readFileSync(file).toString("base64")}`;
  const result = await page.evaluate(
    async ([one, two, from]) => {
      const images = await Promise.all(
        [one, two].map(async (source) => {
          const image = new Image();
          image.src = source;
          await image.decode();
          return image;
        }),
      );
      const width = Math.max(...images.map((image) => image.width));
      const height = Math.max(...images.map((image) => image.height));
      const pixels = images.map((image) => {
        const canvas = new OffscreenCanvas(width, height);
        const context = canvas.getContext("2d");
        context.drawImage(image, 0, 0);
        return context.getImageData(0, 0, width, height).data;
      });
      let changed = 0;
      const boxes = [];
      for (let index = 0; index < width * height; index += 1) {
        const at = index * 4;
        const far =
          Math.abs(pixels[0][at] - pixels[1][at]) +
          Math.abs(pixels[0][at + 1] - pixels[1][at + 1]) +
          Math.abs(pixels[0][at + 2] - pixels[1][at + 2]);
        if (far < 40) continue;
        const [x, y] = [index % width, Math.floor(index / width)];
        // The bar at the bottom shows the memory and CPU of the computer.
        if (x < from || (y > height - 34 && x < width / 2)) continue;
        changed += 1;
        // Rows that lie close together make one box.
        const band = boxes.at(-1);
        if (band && y - band[3] < 14) {
          band[0] = Math.min(band[0], x);
          band[2] = Math.max(band[2], x);
          band[3] = y;
        } else boxes.push([x, y, x, y]);
      }
      if (!changed) return { changed };
      const both = new OffscreenCanvas(width * 2 + 10, height);
      const context = both.getContext("2d");
      context.fillStyle = "white";
      context.fillRect(0, 0, both.width, height);
      images.forEach((image, index) => context.drawImage(image, index * (width + 10), 0));
      context.strokeStyle = "red";
      context.lineWidth = 2;
      for (const at of [0, width + 10])
        for (const [x1, y1, x2, y2] of boxes)
          context.strokeRect(at + x1 - 4, y1 - 4, x2 - x1 + 8, y2 - y1 + 8);
      const bytes = new Uint8Array(
        await (await both.convertToBlob({ type: "image/png" })).arrayBuffer(),
      );
      let text = "";
      for (let index = 0; index < bytes.length; index += 8192)
        text += String.fromCharCode(...bytes.subarray(index, index + 8192));
      return { changed, boxes, image: btoa(text) };
    },
    [load(a), load(b), from],
  );
  if (result.image) NodeFS.writeFileSync(target, Buffer.from(result.image, "base64"));
  return { changed: result.changed, boxes: result.boxes, file: result.image && target };
}

/** The questions the app asked over the WebSocket, with every answer. */
export function requests(frames) {
  const open = new Map();
  const out = [];
  for (const { from, frame } of frames) {
    const id = String(frame.requestId ?? frame.id);
    if (from === "app" && frame._tag === "Request") {
      const request = { tag: frame.tag, payload: frame.payload, values: [], exit: undefined };
      open.set(id, request);
      out.push(request);
    } else if (from === "server" && frame._tag === "Chunk") {
      open.get(id)?.values.push(...frame.values);
    } else if (from === "server" && frame._tag === "Exit") {
      const request = open.get(id);
      if (request) request.exit = frame.exit;
    }
  }
  return out;
}

/** The stored events of a thread. */
export function events(data, threadId) {
  const db = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"), {
    readOnly: true,
    timeout: 5000,
  });
  const rows = db
    .prepare(
      "SELECT event_type AS type, actor_kind AS actor, payload_json AS payload, metadata_json AS metadata FROM orchestration_events WHERE stream_id = ? ORDER BY sequence",
    )
    .all(threadId);
  db.close();
  return rows.map((row) => ({
    ...row,
    payload: JSON.parse(row.payload),
    metadata: JSON.parse(row.metadata),
  }));
}

/** What the tables say about a thread at the end, one list of rows for each table. */
export function tables(data, threadId) {
  const db = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"), {
    readOnly: true,
    timeout: 5000,
  });
  const names = db
    .prepare(
      "SELECT m.name FROM sqlite_master m JOIN pragma_table_info(m.name) c ON c.name = 'thread_id' WHERE m.type = 'table' AND m.name LIKE 'orchestration_v2_projection_%'",
    )
    .all()
    .map(({ name }) => name);
  const out = {};
  for (const name of names) {
    const rows = db.prepare(`SELECT * FROM "${name}" WHERE thread_id = ?`).all(threadId);
    out[name.replace("orchestration_v2_projection_", "")] = rows.map((row) =>
      Object.fromEntries(
        Object.entries(row).map(([key, value]) => {
          if (key.endsWith("_json") && typeof value === "string") return [key, JSON.parse(value)];
          return [key, value instanceof Uint8Array ? `${value.length} bytes` : value];
        }),
      ),
    );
  }
  db.close();
  return out;
}
