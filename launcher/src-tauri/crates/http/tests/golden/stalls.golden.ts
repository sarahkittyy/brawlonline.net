/**
 * Node's fetch (Node 20.19.1's undici, as in the launcher's Electron 34) when the server stalls, with the games
 * catalog's init (`signal: AbortSignal.timeout(ms)`, `cache: "no-store"`) and a timeout shorter and longer than
 * undici's 10 s connect timeout. Three servers on 127.0.0.1: one that accepts and never writes (asked over https
 * it never finishes the TLS handshake, which undici counts in its connect timeout; asked over http it never
 * answers), and one that writes the head and part of the body and then nothing. For each case: the error (of
 * fetch, or of reading the body) with its name, message and cause, and the seconds it took, rounded. A run during
 * one of this PC's loopback stalls (crates/http/PORT_NOTES.md) gets "connect ETIMEDOUT" at once; such a file is
 * not kept. Each listener is warmed first (a connection made and closed).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/http/tests/golden/stalls.golden.ts > src-tauri/crates/http/tests/golden/stalls.json
 */
import net from "net";

import { warm, warmRetries } from "./_raw_server";

net.setDefaultAutoSelectFamily(false);

const PORT = 20410;
type Case = { name: string; scheme: "http" | "https"; port: number; timeoutMs: number };
const cases: Case[] = [];
for (const timeoutMs of [5000, 15000]) {
  const s = timeoutMs / 1000;
  cases.push({ name: `https, the handshake never answered, ${s} s`, scheme: "https", port: 0, timeoutMs });
  cases.push({ name: `http, accepted and never answered, ${s} s`, scheme: "http", port: 0, timeoutMs });
  cases.push({ name: `http, the head and then nothing, ${s} s`, scheme: "http", port: 1, timeoutMs });
}

const sockets = new Set<net.Socket>();
function server(onRequest: (socket: net.Socket) => void): net.Server {
  return net.createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => undefined);
    let got = "";
    socket.on("data", (chunk: Buffer) => {
      got += chunk.toString("latin1");
      if (got.includes("\r\n\r\n")) {
        got = "";
        onRequest(socket);
      }
    });
  });
}

function describe(err: unknown): unknown {
  const e = err as { name?: string; message?: string; code?: unknown; cause?: unknown };
  const out: Record<string, unknown> = { name: e.name, message: e.message };
  if (e.code !== undefined) {
    out.code = e.code;
  }
  if (e.cause !== undefined) {
    out.cause = describe(e.cause);
  }
  return out;
}

async function run(c: Case): Promise<unknown> {
  const started = Date.now();
  const seconds = () => Math.round((Date.now() - started) / 1000);
  let response: Response;
  try {
    response = await fetch(`${c.scheme}://127.0.0.1:${PORT + c.port}/catalog.json`, {
      signal: AbortSignal.timeout(c.timeoutMs),
      cache: "no-store",
    });
  } catch (err) {
    return { error: describe(err), seconds: seconds() };
  }
  try {
    await response.text();
    return { status: response.status, seconds: seconds() };
  } catch (err) {
    return { status: response.status, bodyError: describe(err), seconds: seconds() };
  }
}

async function main() {
  const silent = server(() => undefined);
  const halfBody = server((socket) => socket.write("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf"));
  await new Promise<void>((resolve) => silent.listen(PORT, "127.0.0.1", resolve));
  await new Promise<void>((resolve) => halfBody.listen(PORT + 1, "127.0.0.1", resolve));
  // (a first connection to each, made and closed: this PC at times drops the first connection to a new listener)
  await warm(PORT);
  await warm(PORT + 1);
  const out: unknown[] = [];
  for (const c of cases) {
    out.push({ ...c, result: await run(c) });
    for (const socket of sockets) {
      socket.destroy();
    }
  }
  silent.close();
  halfBody.close();
  let json = JSON.stringify({ node: process.versions.node, cases: out }, null, 1);
  for (const i of [0, 1]) {
    json = json.split(String(PORT + i)).join(`<p${i}>`);
  }
  process.stderr.write(
    `listeners warmed; ${warmRetries()} first connections did not get through and were made again\n`,
  );
  process.stdout.write(`${json}\n`);
  process.exit(0);
}

void main();
