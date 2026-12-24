// Terminals: type, split, another one, a lot of text, resize, close, and after a reload.
export default async ({ look, page, openThread, sleep, reload }) => {
  await openThread("ask a question");
  const type = async (text) => {
    await page.keyboard.type(`${text}\n`);
    await sleep(700);
  };
  await page.keyboard.press("Control+j");
  await sleep(1800);
  await type("echo one");
  await page.keyboard.press("Control+d");
  await sleep(1300);
  await type("echo two");
  await look("terminal-split");
  await page.keyboard.press("Control+n");
  await sleep(1300);
  await type("seq 1 300");
  await page.setViewportSize({ width: 1100, height: 700 });
  await sleep(800);
  await type("stty size");
  await look("terminal-resized");
  await page.keyboard.press("Control+w");
  await sleep(800);
  await look("terminal-closed");
  await reload();
  await sleep(3000);
  await look("terminal-after-reload");
};
