// The page with what the agents used: its figures, its choices, and the prices behind them.
export const options = { alone: true };
export default async ({ look, page, sleep, log }) => {
  await page.getByRole("button", { name: "Usage", exact: true }).first().click();
  await sleep(2500);
  await look("usage");
  const main = page.getByRole("dialog").or(page.getByRole("main")).last();
  const names = async () =>
    main
      .getByRole("button")
      .evaluateAll((all) =>
        all.map((one) => one.getAttribute("aria-label") || one.textContent.trim()).filter(Boolean),
      );
  log("buttons:", await names());
  for (const name of ["Week", "Month", "7 days", "30 days", "90 days", "All time"]) {
    const choice = main
      .getByRole("button", { name, exact: true })
      .or(main.getByRole("tab", { name, exact: true }))
      .or(main.getByRole("radio", { name, exact: true }));
    if (!(await choice.count())) continue;
    await choice.first().click();
    await sleep(1200);
    await look(`usage-${name.replace(" ", "-")}`);
  }
};
