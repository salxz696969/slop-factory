// A conversation with Codex: an answer, tools, an error, and the title that a model makes.
export default async ({ look, page, send, done, store, sleep, log }) => {
  await send("hello codex");
  await done();
  await look("codex-first");
  await send("use tools");
  await done();
  await page
    .getByRole("button", { name: /Worked for/ })
    .first()
    .click();
  await look("codex-tools");
  await send("give an error");
  await done();
  await look("codex-error");
  // How far the thread is from its end: it should stay there by itself.
  const left = () =>
    page.evaluate(() =>
      [...document.querySelectorAll("main *")]
        .filter(
          (box) => /auto|scroll/.test(getComputedStyle(box).overflowY) && box.clientHeight > 300,
        )
        .map((box) => Math.round(box.scrollHeight - box.scrollTop - box.clientHeight)),
    );
  log("pixels to the end:", await left());
  await sleep(3000);
  log("and later:", await left());
  store("codex");
};
