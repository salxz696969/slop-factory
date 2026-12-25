// The activity log and the idea box.
export const options = { alone: true };
export default async ({ it, look, page, sleep, log }) => {
  await page.keyboard.press("Alt+n");
  await sleep(500);
  await page.keyboard.type("A made-up idea");
  await page.keyboard.press("Enter");
  await sleep(600);
  await look("idea-saved");
  await page.getByRole("button", { name: "Activity and ideas" }).first().click();
  await sleep(800);
  await look("activity");
  const { readdirSync, readFileSync } = await import("node:fs");
  log("ideas.md", readFileSync(`${it.data}/ideas.md`, "utf8"));
  const [month] = readdirSync(`${it.data}/activity`);
  const lines = readFileSync(`${it.data}/activity/${month}`, "utf8")
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  log(
    "activity",
    [...new Set(lines.map((line) => Object.keys(line).join(",")))].toSorted().join(" / "),
  );
};
