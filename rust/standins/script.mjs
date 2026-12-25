// The words of a message choose what the stand-in agents do: tools, approve, question, todo, slow,
// error, limit, die, removal, rule, network, linger, refuse, deaf, propose, recall, forget, or "stream 400 20" for 400 words, one every 20 ms. NOTES.md explains them.
import * as NodeFS from "node:fs";

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Set STANDIN_LOG to a file to see how a server starts the program and what it sends. */
export function log(kind, value) {
  if (!process.env.STANDIN_LOG) return;
  NodeFS.appendFileSync(
    process.env.STANDIN_LOG,
    `${JSON.stringify({ pid: process.pid, kind, value })}\n`,
  );
}

export function choose(text) {
  const words = text.toLowerCase();
  const stream = /\bstream (\d+)(?: (\d+))?/.exec(words);
  if (stream) return { name: "stream", count: Number(stream[1]), wait: Number(stream[2] ?? 20) };
  for (const name of [
    "tools",
    "approve",
    "question",
    "todo",
    "slow",
    "error",
    "limit",
    "die",
    "removal",
    "rule",
    "network",
    "linger",
    "refuse",
    "deaf",
    "propose",
    "recall",
    "forget",
  ]) {
    if (new RegExp(`\\b${name}\\b`).test(words)) return { name };
  }
  return { name: "echo" };
}

export function* words(count) {
  for (let index = 1; index < count; index++) yield `word${index}${index % 10 ? " " : ".\n\n"}`;
  yield "finished.";
}

/** Reads one JSON message per line. */
export function lines(input, onMessage, onEnd) {
  let rest = "";
  input.setEncoding("utf8");
  input.on("data", (chunk) => {
    const parts = (rest + chunk).split("\n");
    rest = parts.pop();
    for (const part of parts) if (part.trim()) onMessage(JSON.parse(part));
  });
  input.on("end", onEnd);
}

/** The answer to a request for a small text, such as a title: the first words of the message.
 * "notitle" gives an error. */
export async function title(prompt) {
  log("text", prompt);
  await sleep(300);
  const said = /(?:User message|USER):\n(.*)/.exec(prompt)?.[1] ?? "";
  if (/\bnotitle\b/.test(prompt)) return undefined;
  if (prompt.startsWith("You write concise git commit messages."))
    return { subject: "Add what is new.", body: "- one thing", branch: "new things" };
  if (prompt.startsWith("You generate concise git branch names."))
    return { branch: `Work on ${said.split(/\s+/).slice(0, 4).join(" ")}!` };
  if (prompt.startsWith("You help one person to use their desktop app"))
    return { tips: [{ command: "terminal.toggle", reason: "You open it many times a day." }] };
  return { title: `About ${said.split(/\s+/).slice(0, 4).join(" ")}`, needsRefinement: false };
}
