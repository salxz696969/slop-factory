// Asks both servers the same: node bench/ask.mjs <folder with userdata> <method> '<payload>'
// The TypeScript server runs on that folder, the Rust server (port 16774 or RUST_PORT) on a copy
// made with `slop-factory-server import`. Copy again when a check needed a new session.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";

const root = NodePath.resolve(import.meta.dirname, "../..");
const cli = NodePath.join(root, "apps/server/src/bin.ts");

/** A session of the original server, with only some permissions when `scopes` names them. */
export function issueToken(folder, ...scopes) {
  const kept = NodePath.join(folder, `trial-token-${scopes.join("-").replaceAll(":", ".")}`);
  if (NodeFS.existsSync(kept)) return NodeFS.readFileSync(kept, "utf8");
  const only = scopes.flatMap((scope) => ["--scope", scope]);
  const out = NodeChildProcess.execFileSync(
    process.execPath,
    [cli, "auth", "session", "issue", "--base-dir", folder, "--token-only", ...only],
    { encoding: "utf8", env: { ...process.env, T3CODE_TELEMETRY_ENABLED: "false" } },
  );
  const token = out.split("\n").find((line) => line.startsWith("ey"));
  NodeFS.writeFileSync(kept, token, { mode: 0o600 });
  return token;
}

export const ports = (folder) => ({
  typescript: JSON.parse(
    NodeFS.readFileSync(NodePath.join(folder, "userdata/server-runtime.json"), "utf8"),
  ).port,
  rust: Number(process.env.RUST_PORT ?? 16774),
});

/** A connection that answers `call` with the method's result and `watch` with each of its values. */
export async function connect(port, token) {
  const socket = new WebSocket(`ws://127.0.0.1:${port}/ws?orchestrationProtocol=2`, {
    headers: { authorization: `Bearer ${token}` },
  });
  const open = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    for (const frame of [JSON.parse(data)].flat()) {
      const request = open.get(String(frame.requestId));
      if (frame._tag === "Chunk") {
        request?.onValues(frame.values);
        socket.send(JSON.stringify({ _tag: "Ack", requestId: frame.requestId }));
      } else if (frame._tag === "Exit") {
        open.delete(String(frame.requestId));
        request?.onExit(frame.exit);
      }
    }
  };
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error(`No connection on port ${port}`));
  });
  const send = (tag, payload, onValues, onExit) => {
    const id = String(last++);
    open.set(id, { onValues, onExit });
    socket.send(JSON.stringify({ _tag: "Request", id, tag, payload, headers: [] }));
    return () => socket.send(JSON.stringify({ _tag: "Interrupt", requestId: id }));
  };
  return {
    /** `{ ok }`, `{ error }` or `{ defect }`; a stream's values are gathered in `values`. */
    call: (tag, payload = {}, limit = 30_000) =>
      new Promise((resolve) => {
        const values = [];
        const stop = send(tag, payload, (more) => values.push(...more), finish);
        const timer = setTimeout(() => {
          stop();
          resolve({ open: true, values });
        }, limit);
        function finish(exit) {
          clearTimeout(timer);
          const seen = values.length > 0 ? { values } : {};
          if (exit._tag === "Success") return resolve({ ok: exit.value ?? null, ...seen });
          const cause = exit.cause[0];
          resolve(
            cause._tag === "Fail"
              ? { error: cause.error, ...seen }
              : { defect: cause.defect?.message ?? cause._tag, ...seen },
          );
        }
      }),
    watch: (tag, payload, onValue) =>
      send(
        tag,
        payload,
        (values) => values.forEach(onValue),
        () => {},
      ),
    close: () => socket.close(),
  };
}

/** Paths at which two values differ, at most `limit` of them. */
export function differences(left, right, at = "", found = [], limit = 20) {
  if (found.length >= limit || Object.is(left, right)) return found;
  const both = [left, right];
  if (both.every(Array.isArray) || both.every((v) => v?.constructor === Object)) {
    for (const key of new Set(both.flatMap(Object.keys)))
      differences(left[key], right[key], `${at}.${key}`, found, limit);
  } else {
    const show = (value) => (JSON.stringify(value) ?? "nothing").slice(0, 160);
    found.push(`${at || "."}: TypeScript ${show(left)}, Rust ${show(right)}`);
  }
  return found;
}

export async function both(folder, scopes = []) {
  const token = issueToken(folder, ...scopes);
  const at = ports(folder);
  const [typescript, rust] = await Promise.all([
    connect(at.typescript, token),
    connect(at.rust, token),
  ]);
  return {
    typescript,
    rust,
    /** Asks both and prints "same" or the differences. `ignore` clears what may differ. */
    async compare(tag, payload, ignore = (value) => value, limit = 30_000) {
      const [left, right] = await Promise.all(
        [typescript, rust].map((server) => server.call(tag, payload, limit)),
      );
      const found = differences(ignore(structuredClone(left)), ignore(structuredClone(right)));
      const text = JSON.stringify(payload).slice(0, 100);
      console.log(found.length === 0 ? "same     " : "DIFFERENT", tag, text);
      for (const line of found) console.log("   ", line);
      return { left, right, same: found.length === 0 };
    },
    close: () => (typescript.close(), rust.close()),
  };
}

if (import.meta.main) {
  const [folder, method, payload = "{}"] = process.argv.slice(2);
  const servers = await both(folder);
  const { left } = await servers.compare(method, JSON.parse(payload), undefined, 5000);
  if (process.env.SHOW) console.log(JSON.stringify(left, null, 1));
  servers.close();
}
