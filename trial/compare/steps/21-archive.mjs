// Threads that were quiet for a long time (`stage.mjs` makes two of them old).
export default async ({ look, threads, page, sleep }) => {
  await sleep(3000);
  const open = threads.getByRole("button", { name: "Expand Archive" });
  await open.click();
  await look("old-threads");
  await threads.getByRole("combobox", { name: "Search threads" }).click();
  await page.keyboard.type("give an error", { delay: 20 });
  await sleep(1200);
  await look("old-search");
};
