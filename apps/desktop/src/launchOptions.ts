// oxlint-disable effecttsgo/node-builtin-import -- Runs at process start, before any Effect runtime exists.
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

import * as Electron from "electron";

import { resolveLaunchOptions } from "./launchOptions.logic.ts";

const realPath = (path: string): string => {
  try {
    return NodeFS.realpathSync.native(path);
  } catch {
    const parent = NodePath.dirname(path);
    return parent === path ? path : NodePath.join(realPath(parent), NodePath.basename(path));
  }
};

const entries = (folder: string): readonly string[] => {
  try {
    return NodeFS.readdirSync(folder).map((name) => NodePath.join(folder, name));
  } catch {
    return [];
  }
};

const options = resolveLaunchOptions({
  args: process.argv.slice(1),
  env: process.env,
  homeDirectory: NodeOS.homedir(),
  path: NodePath,
  realPath,
  written: (folder) => [folder, ...entries(folder), ...entries(NodePath.join(folder, "userdata"))],
  hasOtherName: (path) => (NodeFS.statSync(path, { throwIfNoEntry: false })?.nlink ?? 1) > 1,
});

if ("refused" in options) {
  Electron.dialog.showErrorBox("Slop Factory cannot start", options.refused);
  process.exit(1);
}

// Dark only, also for the title bar and before the page has loaded.
Electron.nativeTheme.themeSource = "dark";
process.env.T3CODE_HOME = options.dataDirectory;
process.env.T3CODE_PORT = options.port;
process.env.T3CODE_DISABLE_AUTO_UPDATE = "1";
process.env.T3CODE_TELEMETRY_ENABLED = "false";
