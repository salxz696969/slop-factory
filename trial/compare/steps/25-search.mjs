// Finding words in messages: in the address of a link, with an accent, with a typing mistake, in parts.
export default async ({ look, page, send, done, store, sleep }) => {
  await send("the café at [our page](https://example.com/zebrafish) is **notable**");
  await done();
  store("search");
  await page.keyboard.press("Control+Shift+p");
  await sleep(500);
  for (const [name, words] of [
    ["address", "zebrafish"],
    ["label", "our page"],
    ["accent", "cafe"],
    ["mistake", "notabel"],
    ["marks", "is notable"],
    ["order", "notable cafe"],
    ["quoted", '"page is"'],
    ["nothing", "qqqqzzz"],
  ]) {
    await page.keyboard.press("Control+a");
    await page.keyboard.type(words, { delay: 10 });
    await sleep(1300);
    await look(`search-${name}`);
  }
};
