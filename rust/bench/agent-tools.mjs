// Speaks to `/mcp` as an agent does. The key comes from a stand-in agent that wrote down its
// standard input. `node agent-tools.mjs <file with that input>` writes tools.jsonl again.
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";

/** The address and key that a server gave an agent when it started it. */
export function keyFrom(file) {
  const found = /"url":"(http[^"]+\/mcp)"[^}]*"headers":\{"Authorization":"(Bearer [^"]+)"/.exec(
    NodeFS.readFileSync(file, "utf8"),
  );
  if (!found) throw new Error(`No key in ${file}`);
  return { url: found[1], authorization: found[2] };
}

export async function post(url, authorization, body, headers = {}, method = "POST") {
  const response = await fetch(url, {
    method,
    headers: {
      accept: "application/json, text/event-stream",
      "content-type": "application/json",
      ...(authorization ? { authorization } : {}),
      ...headers,
    },
    ...(method === "POST" ? { body: typeof body === "string" ? body : JSON.stringify(body) } : {}),
  });
  const text = await response.text();
  return {
    status: response.status,
    session: response.headers.get("mcp-session-id"),
    protocol: response.headers.get("mcp-protocol-version"),
    body: text.trimStart().startsWith("{") ? JSON.parse(text) : text,
  };
}

/** An open session; `tool` answers with the result or the error of one call. */
export async function open({ url, authorization }) {
  const ask = (id, method, params) => ({ jsonrpc: "2.0", id, method, params });
  const client = { name: "check", version: "1" };
  const start = { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: client };
  const { session } = await post(url, authorization, ask(1, "initialize", start));
  const headers = { "mcp-session-id": session, "mcp-protocol-version": "2025-06-18" };
  return {
    headers,
    call: (method, params) => post(url, authorization, ask(7, method, params), headers),
    tool: async (name, args) => {
      const params = { name, arguments: args };
      const { body } = await post(url, authorization, ask(7, "tools/call", params), headers);
      return body.result ?? { error: body.error };
    },
  };
}

if (import.meta.main) {
  const agent = await open(keyFrom(process.argv[2]));
  const { body } = await agent.call("tools/list", {});
  const file = NodePath.resolve(import.meta.dirname, "../src/extra/agent_tools/tools.jsonl");
  NodeFS.writeFileSync(file, body.result.tools.map((tool) => `${JSON.stringify(tool)}\n`).join(""));
  console.log(`${body.result.tools.length} tools`);
}
