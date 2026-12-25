// Starts the server of a packed Windows build as the app does, but without the window, which some
// versions of Wine cannot show. When it is ready, its pipe ends as when the app closes. Used by
// make-compile-cache.sh, with the app's own program as Node and a data folder and a port.
const { spawn } = require("node:child_process");
const path = require("node:path");

const [data, port] = process.argv.slice(2);
const resources = path.join(path.dirname(process.execPath), "resources");
const started = Date.now();
const say = (what) => console.log(`${what} after ${((Date.now() - started) / 1000).toFixed(1)} s`);
const server = spawn(
  process.execPath,
  [
    "--require",
    path.join(resources, "app.asar/apps/desktop/dist-electron/compileCache.cjs"),
    path.join(resources, "server.asar/apps/server/dist/bin.mjs"),
    "--bootstrap-fd",
    "3",
  ],
  { cwd: data, stdio: ["ignore", "inherit", "inherit", "pipe", "pipe", "pipe", "pipe", "pipe"] },
);
server.stdio[3].end(
  `${JSON.stringify({
    mode: "desktop",
    noBrowser: true,
    port: Number(port),
    t3Home: data,
    host: "127.0.0.1",
    desktopBootstrapToken: "only-for-this-start",
    shellEnvironmentPrepared: true,
    tailscaleServeEnabled: false,
    tailscaleServePort: 443,
    desktopTelemetryFd: 4,
    desktopTelemetryControlFd: 5,
    desktopAppUpdate: false,
    desktopBrowserFd: 6,
    desktopBrowserControlFd: 7,
  })}\n`,
);
for (const pipe of server.stdio.slice(3)) pipe.on("error", () => {});
server.stdio[7].resume();
server.stdio[4].write(
  `${JSON.stringify({ version: 1, type: "desktopTelemetryHello", electronPid: process.pid })}\n`,
);
let answer = "";
let ready = false;
let asked = 0;
server.stdio[5].on("data", (chunk) => {
  answer += chunk;
  if (ready || !answer.includes('"serverReady"')) return;
  ready = true;
  say("Server ready");
  // The server writes its compiled code just after it is ready.
  setTimeout(() => {
    say("Pipe ended");
    asked = Date.now();
    server.stdio[4].end();
  }, 4000);
});
const late = setTimeout(() => {
  say("Server had to be killed");
  server.kill();
  process.exitCode = 1;
}, 90_000);
server.on("exit", (code) => {
  clearTimeout(late);
  say(`Server ended with ${code}`);
  // 130 is a server that closed everything. The app kills one that needs more than five seconds.
  if (!asked || code !== 130 || Date.now() - asked > 5000) process.exitCode = 1;
});
