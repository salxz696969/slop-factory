import { assert, describe, it } from "@effect/vitest";
// oxlint-disable-next-line effecttsgo/node-builtin-import -- The options are resolved before any Effect runtime exists.
import * as NodePath from "node:path";

import { resolveLaunchOptions } from "./launchOptions.logic.ts";

const resolve = (
  args: readonly string[],
  env: Record<string, string> = {},
  realPath = (path: string) => path,
  hasOtherName = false,
) =>
  resolveLaunchOptions({
    args,
    env,
    homeDirectory: "C:\\Users\\me",
    path: NodePath.win32,
    realPath,
    written: (folder) =>
      ["", "\\window", "\\userdata", "\\userdata\\logs"].map((part) => folder + part),
    hasOtherName: () => hasOtherName,
  });

describe("resolveLaunchOptions", () => {
  it("prefers the command line to the environment and the environment to its own folder", () => {
    const env = { T3CODE_HOME: "D:\\env", T3CODE_PORT: "14000" };
    assert.deepEqual(resolve([]), {
      dataDirectory: "C:\\Users\\me\\.slop-factory-electron",
      port: "13973",
    });
    assert.deepEqual(resolve([], env), { dataDirectory: "D:\\env", port: "14000" });
    assert.deepEqual(resolve(["--data-dir=D:\\line", "--port", "14001"], env), {
      dataDirectory: "D:\\line",
      port: "14001",
    });
  });

  it("refuses the everyday data, however it is reached", () => {
    for (const folder of ["C:\\Users\\me\\.t3", "c:\\users\\ME\\.T3\\dev", "D:\\link"]) {
      const realPath = (path: string) => path.replace("D:\\link", "C:\\Users\\me\\.t3\\dev");
      assert.property(resolve(["--data-dir", folder], {}, realPath), "refused", folder);
      assert.property(resolve([], { T3CODE_HOME: folder }, realPath), "refused", folder);
    }
    assert.notProperty(resolve(["--data-dir", "C:\\Users\\me\\.t3-copy"]), "refused");
    for (const link of ["D:\\trial\\userdata", "D:\\trial\\userdata\\logs", "D:\\trial\\window"]) {
      const realPath = (path: string) => path.replace(link, "C:\\Users\\me\\.t3\\dev");
      assert.property(resolve(["--data-dir=D:\\trial"], {}, realPath), "refused", link);
    }
    assert.property(resolve(["--data-dir=D:\\trial"], {}, undefined, true), "refused");
  });

  it("refuses an empty folder and a port that is not one", () => {
    for (const args of [["--data-dir="], ["--port", "0"], ["--port", "99999"], ["--port=x"]]) {
      assert.property(resolve(args), "refused", args.join(" "));
    }
  });
});
