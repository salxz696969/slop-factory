// Files that change while the panel is open: when they appear, and whether the list blinks.
export const options = { alone: true };
export default async ({ it, look, page, openThread, sleep, log }) => {
  const { writeFileSync, rmSync } = await import("node:fs");
  await openThread("use tools");
  await page.keyboard.press("Control+d");
  await sleep(2000);
  await page.evaluate(() => {
    const seen = [];
    const begun = performance.now();
    const step = () => {
      const files = [
        ...document.querySelectorAll(
          "button[aria-label^='Expand '], button[aria-label^='Collapse ']",
        ),
      ]
        .map((button) => button.getAttribute("aria-label").replace(/^\w+ /, ""))
        .filter((name) => /\.(ts|txt)$/.test(name));
      const now = files.join(" ");
      if (seen.at(-1)?.[1] !== now) seen.push([Math.round(performance.now() - begun), now]);
      if (performance.now() - begun < 16_000) requestAnimationFrame(step);
      else globalThis.seenFiles = seen;
    };
    step();
  });
  await sleep(1000);
  writeFileSync(`${it.project}/live.txt`, "one\n");
  await sleep(5000);
  writeFileSync(`${it.project}/live.txt`, "one\ntwo\n");
  await sleep(5000);
  rmSync(`${it.project}/live.txt`);
  await page.waitForFunction(() => globalThis.seenFiles, undefined, { timeout: 15_000 });
  for (const [at, files] of await page.evaluate(() => globalThis.seenFiles))
    log(`${at} ms: ${files || "(nothing)"}`);
  await look("changes-live");
};
