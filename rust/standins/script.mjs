// The words of a message choose what the stand-in agents do: tools, approve, question, todo, slow,
// error, limit, die, removal, rule, network, linger, background, refuse, deaf, propose, recall, forget, "lump 1600", "drip 1600", or "stream 400 20" for 400 words, one every 20 ms. NOTES.md explains them.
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
  // "lump 1600": a reply of so many letters at once after a tool call. "drip 1600": in small pieces.
  const reply = /\b(lump|drip) (\d+)/.exec(words);
  if (reply) return { name: reply[1], letters: Number(reply[2]) };
  // "spell /tmp/reply.md": the words of a file, in small pieces.
  const spell = /\bspell (\S+)/.exec(text);
  if (spell) return { name: "spell", file: spell[1] };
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
    "background",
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

/** A reply with all kinds of Markdown, about this long. */
export function markdown(letters) {
  const parts = [
    "Some **bold words**, a [link](https://example.com/page), `code` and *slanted words* stand in this sentence, which goes on for more than one line of the conversation.",
    "## A heading",
    "- one thing with **bold** words\n- another thing, which is so long that it needs a second line in the conversation, as things in lists often do\n- the last thing",
    '```rust\nfn main() {\n    let words = 12;\n    println!("{words}");\n}\n```',
    "| Name | What it does |\n| --- | --- |\n| first | The first row |\n| second | The second row with more words |",
    "> A quote with some words in it.",
  ];
  let text = "";
  for (let place = 0; text.length < letters; place++) text += `${parts[place % parts.length]}\n\n`;
  return `${text}The end.`;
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
  // How a reply ended. The stand-in agents ask with a question mark and are done otherwise.
  if (prompt.startsWith("A coding agent ended its turn.")) {
    const reply = /<reply>\n([^]*)\n<\/reply>/.exec(prompt)?.[1] ?? "";
    return reply.trimEnd().endsWith("?")
      ? { kind: "asks", why: "go on?" }
      : { kind: "done", why: "" };
  }
  return { title: `About ${said.split(/\s+/).slice(0, 4).join(" ")}`, needsRefinement: false };
}
