// oxlint-disable effecttsgo/node-builtin-import -- enables Node's module compile cache at process start, before any Effect runtime exists
import * as NodeFS from "node:fs";
import * as NodeModule from "node:module";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import { enableRuntimeCompileCache } from "../../../scripts/lib/compile-cache.ts";
import { enablePreparedServerCache } from "../../../scripts/lib/server-compile-cache.ts";

const MAIN_PROCESS_FLUSH_DELAY_MS = 15_000;

// The Windows build ships a cache from its own first start beside the archives. Its names are
// relative to this folder, so it is still found after the app folder moves, also to another drive
// than the temp folder.
function enableShippedCache(): boolean {
  // oxlint-disable-next-line t3code/no-global-process-runtime -- Loads before any Effect runtime.
  if (process.platform !== "win32") return false;
  const archive = NodePath.resolve(__dirname, "../../..");
  if (NodePath.basename(archive) !== "app.asar") return false;
  const directory = NodePath.join(NodePath.dirname(archive), "compile-cache");
  if (!NodeFS.existsSync(directory)) return false;
  const { status } = NodeModule.enableCompileCache({ directory, portable: true });
  if (status !== NodeModule.constants.compileCacheStatus.ENABLED) return false;
  // The server flushes when it is ready. Closing the window can end this process without a flush.
  if (process.env.ELECTRON_RUN_AS_NODE !== "1") {
    // oxlint-disable-next-line effecttsgo/global-timers -- Runs before any Effect runtime.
    setTimeout(() => NodeModule.flushCompileCache(), MAIN_PROCESS_FLUSH_DELAY_MS).unref();
  }
  return true;
}

// Linux /tmp is shared; macOS and Windows temp dirs are per user.
// AppImage mounts change paths each launch, so Node's path-keyed cache would miss and accumulate copies.
try {
  if (
    !enableShippedCache() &&
    (!process.env.APPIMAGE || process.env.ELECTRON_RUN_AS_NODE === "1")
  ) {
    const cacheRoot =
      // oxlint-disable-next-line t3code/no-global-process-runtime -- Loads before any Effect runtime.
      process.platform === "linux"
        ? process.env.XDG_CACHE_HOME || NodePath.join(NodeOS.homedir(), ".cache")
        : NodeOS.tmpdir();
    const directory = NodePath.join(cacheRoot, "t3code", "compile-cache");
    const prepared =
      process.env.ELECTRON_RUN_AS_NODE === "1" &&
      enablePreparedServerCache(process.argv[1] ?? "", directory);
    if (!prepared && !process.env.APPIMAGE) {
      enableRuntimeCompileCache(directory);
    }
  }
} catch {}
