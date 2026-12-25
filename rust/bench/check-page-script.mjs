// Tries `page.js`, which agents use to look at a page and act on it, in a real Chromium, with the same
// commands of the protocol that `browser.rs` sends: node rust/bench/check-page-script.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)("playwright");
const script = readFileSync(new URL("../src/extra/agent_tools/page.js", import.meta.url), "utf8").trim();
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
const protocol = await page.context().newCDPSession(page);

const run = async (call) => {
  const { frameTree } = await protocol.send("Page.getFrameTree");
  const world = { frameId: frameTree.frame.id, worldName: "slop-factory" };
  const { executionContextId } = await protocol.send("Page.createIsolatedWorld", world);
  const answer = await protocol.send("Runtime.evaluate", {
    expression: `(${script}).${call}`,
    contextId: executionContextId,
    returnByValue: true,
  });
  if (answer.exceptionDetails) throw new Error(answer.exceptionDetails.exception.description);
  return answer.result.value;
};
const click = async (locator) => {
  const at = await run(`point(${JSON.stringify(locator)})`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
    await protocol.send("Input.dispatchMouseEvent", { type, ...at, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 });
  }
};
const refOf = (tree, words) => /\[ref=(e\d+)\]/.exec(tree.split("\n").find((line) => line.includes(words)))[1];

await page.setContent(`
  <title>Shop</title><h1>Orders</h1>
  <label for="n">Name</label><input id="n" value="old">
  <input type="password" value="secret" aria-label="Password">
  <button onclick="window.clicks = (window.clicks ?? 0) + 1">Save</button><button hidden>Ghost</button>
  <select aria-label="Size"><option>Small</option><option value="l">Large</option></select>
  <div style="height: 3000px"></div>
  <div id="host"></div><a href="#end">To the <b>end</b></a>
  <script>host.attachShadow({ mode: "open" }).innerHTML = "<button onclick='window.shadow = 1'>Inside</button>"</script>`);

const seen = await run("snapshot()");
assert.equal(seen.title, "Shop");
assert.match(seen.visibleText, /Orders/);
assert.match(seen.accessibilityTree, /- textbox "Name" value="old" \[ref=e\d+\]/);
assert.match(seen.accessibilityTree, /- button "Inside"/);
assert.ok(!seen.accessibilityTree.includes("secret") && !seen.accessibilityTree.includes("Ghost"));

await click(`aria-ref=${refOf(seen.accessibilityTree, '"Save"')}`);
await click("text=save");
await click('role=button[name="Save"]');
assert.equal(await page.evaluate("window.clicks"), 3);
await click('role=button[name="inside"]');
assert.equal(await page.evaluate("window.shadow"), 1);

await run('focus("css=#n", true)');
await protocol.send("Input.insertText", { text: "new" });
assert.equal(await page.evaluate("n.value"), "new");
assert.deepEqual(await run('choose("css=select", ["Large"])'), ["l"]);
await run("scroll(null, 0, 500)");
assert.ok((await page.evaluate("scrollY")) > 0);
assert.equal(await run('holds({ text: "Orders", selector: "#n" })'), true);
assert.equal(await run('holds({ text: "Nothing like this" })'), false);
await assert.rejects(run('point("css=.none")'), /Nothing matches/);
await assert.rejects(run('point("role=button")'), /elements match/);
assert.equal(await page.evaluate("typeof globalThis.slopFactory"), "undefined", "the page does not see it");
await browser.close();
console.log("page.js does what the agents need.");
