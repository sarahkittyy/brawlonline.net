/* eslint-disable */
import fs from "fs";
import Module from "module";
import net from "net";
import path from "path";
net.setDefaultAutoSelectFamily(false);
const quiet = () => {};
const fakeLog: any = { error: quiet, warn: quiet, info: quiet, verbose: quiet, debug: quiet, silly: quiet };
fakeLog.scope = () => fakeLog;
const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") return { __esModule: true, default: fakeLog };
  return originalLoad.call(this, request, ...rest);
};
const { AccountsHttpClient } = require("../../../../../src/accounts/client");
const { SessionStore } = require("../../../../../src/accounts/session_store");
const { AccountsManager } = require("../../../../../src/accounts/accounts_manager");
const UID = "u1";
const dir = process.argv[2];
const file = path.join(dir, "sessions.json");
fs.writeFileSync(file, JSON.stringify({ version: 1, sessions: { [UID]: "plain:tok" } }));
const events: string[] = [];
let conn = 0;
const server = net.createServer((socket) => {
  const id = ++conn;
  events.push(`accept ${id}`);
  let buf = "";
  socket.on("error", () => {});
  socket.on("data", (d) => {
    buf += d;
    if (buf.includes("\r\n\r\n")) {
      events.push(`request ${id} ${buf.split(" ")[1]}`);
      socket.end("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
    }
  });
});
server.listen(19811, "127.0.0.1", async () => {
  const tally: Record<string, number> = {};
  for (let i = 0; i < Number(process.argv[3] ?? 20); i++) {
    events.length = 0;
    conn = 0;
    const store = new SessionStore(file, null);
    store.loadSync();
    const manager = new AccountsManager(new AccountsHttpClient("http://127.0.0.1:19811", "ua"), store);
    manager.prefetchAtStart(UID);
    for (let t = 0; t < 600 && events.filter((e) => e.startsWith("request")).length < 2; t++) {
      await new Promise((r) => setTimeout(r, 50));
    }
    const key = events.join(" | ");
    tally[key] = (tally[key] ?? 0) + 1;
  }
  console.log(JSON.stringify(tally, null, 1));
  server.close();
});
