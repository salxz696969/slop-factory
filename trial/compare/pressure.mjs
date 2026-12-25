// Keeps the processor busy for 40 seconds and compares what both servers say about the computer.
//   trial/compare/sandbox.sh node trial/compare/pressure.mjs
import * as NodeAssert from "node:assert/strict";
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import { connect } from "../../rust/standins/client.mjs";
import { cookieOf, folders, SIDES, sleep, startServer, stop } from "./stage.mjs";

const servers = [];
const seen = { ts: [], rs: [] };
const busy = [];
try {
  const windows = await Promise.all(
    ["ts", "rs"].map(async (side) => {
      const { home, data } = folders(side);
      NodeFS.rmSync(home, { recursive: true, force: true });
      NodeFS.mkdirSync(data, { recursive: true });
      const server = await startServer(side);
      servers.push(server);
      const window = await connect(SIDES[side].server, await cookieOf(side, server.code));
      window
        .call("subscribeServerConfig", { hostPressure: true }, (event) => {
          if (event.type === "hostPressureUpdated") seen[side].push(event.payload);
        })
        .catch(() => {});
      return window;
    }),
  );
  for (let left = 2 * NodeOS.availableParallelism(); left > 0; left--)
    busy.push(NodeChildProcess.spawn(process.execPath, ["-e", "for (;;);"]));
  await sleep(40_000);
  for (const [index, side] of ["ts", "rs"].entries()) {
    for (const one of seen[side]) console.log(side, JSON.stringify(one));
    console.log(side, JSON.stringify(await windows[index].call("server.getHostResources", {})));
  }
} finally {
  for (const one of busy) one.kill();
  await Promise.all(servers.map((server) => stop(server)));
}
const plain = (all) => all.map((one) => ({ ...one, severeSince: Object.keys(one.severeSince) }));
NodeAssert.deepEqual(plain(seen.rs), plain(seen.ts));
console.log("the same");
