import * as NodePath from "node:path";
import * as NodeFS from "node:fs";
import { root, sleep } from "./stage.mjs";

export async function signIn(it) {
  await it.page.goto(`/pair#token=${it.server.code}`);
  await it.page.getByRole("textbox").first().waitFor({ timeout: 60_000 });
}
/** What scripts and steps use all the time. */
export function tools(it) {
  const { page } = it;
  const shots = NodePath.join(root, "shots");
  NodeFS.mkdirSync(shots, { recursive: true });
  return {
    sleep,
    shot: (name) =>
      page.screenshot({
        path: NodePath.join(shots, `${name}-${it.side}.png`),
        animations: "disabled",
      }),
    text: (selector = "body") => page.locator(selector).first().innerText(),
  };
}
