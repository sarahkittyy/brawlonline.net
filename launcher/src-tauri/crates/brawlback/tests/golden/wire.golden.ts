/**
 * What server_api.ts and ws_client.ts do: httpBase, isLocalServer and accountFrom over many inputs,
 * WebSocket frames encoded and decoded (damaged and cut ones too), every call of
 * BrawlbackServerApi over a stand-in fetch's answers (the requests it makes, what it answers or
 * throws), and openWebSocket against a stand-in server on 127.0.0.1 (the handshake request, the
 * frames the client sends, the messages and the close reason it reports, or why it failed).
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/wire.golden.ts > src-tauri/crates/brawlback/tests/golden/wire.json
 */
import net from "net";

import {
  accountFrom,
  BrawlbackServerApi,
  httpBase,
  isLocalServer,
} from "../../../../../src/dolphin/brawlback/server_api";
import { decodeFrames, encodeFrame, openWebSocket } from "../../../../../src/dolphin/brawlback/ws_client";

net.setDefaultAutoSelectFamily(false);

const attempt = <T>(fn: () => T) => {
  try {
    return { ok: fn() };
  } catch (err) {
    return { error: (err as Error).message };
  }
};

const urls = [
  "wss://15.204.91.26",
  "wss://15.204.91.26/path?x=1#h",
  "wss://mm.brawlback.gg",
  "wss://MM.Brawlback.GG:443/",
  "wss://host:8443/a/b",
  "wss://host:443",
  "wss://host:80",
  "wss://user:pw@host/",
  "https://host/x",
  "ws://127.0.0.1:18590",
  "ws://localhost:80/v1",
  "ws://localhost",
  "http://127.0.0.1:5000/",
  "ws://127.0.0.2:1",
  "ws://example.com",
  "http://example.com",
  "ftp://host",
  "not a url",
  "",
  "wss://[::1]:9000",
  "ws://[::1]:9000",
  "wss://xn--bcher-kva.example",
  "wss://bücher.example",
];

const accounts = [
  { id: "u1", username: "sara", display_name: "Sara", avatar_url: "https://gravatar.com/a.png" },
  { id: "u1", username: "sara", avatar_url: "https://example.com/track.png" },
  { id: "u1", username: "sara", display_name: "", avatar_url: "https://www.gravatar.com/avatar/x?s=80" },
  { id: "u1", avatar_url: "http://gravatar.com/a.png" },
  { id: "u1", username: 5, display_name: 7, avatar_url: 9 },
  { id: "u1", avatar_url: "https://evilgravatar.com/a.png" },
  { id: "u1", avatar_url: "https://GRAVATAR.com/a b.png" },
  { id: "u1", avatar_url: "https://gravatar.com:8443/../a.png" },
  { id: "u1", avatar_url: "not a url" },
  { id: "" },
  { id: 5 },
  { username: "sara" },
  [],
  null,
  "u1",
];

const frameInputs = [
  "",
  "81",
  "8100",
  "810568656c6c6f",
  "010268650080036c6c6f",
  "817e0003616263",
  "817e00",
  "817f0000000000000003616263",
  "817f00000000004000000000",
  "818568656c6c6f",
  "81850102030469676f686e",
  "8185010203",
  "890170" + "8a00" + "880203e8",
  "0f0161",
  "81056865",
];

async function serverCalls() {
  type Answer = { status?: number; body?: string; throws?: string; bodyThrows?: boolean };
  const answers: Answer[] = [
    { status: 200, body: JSON.stringify({ token: "t1", user: { id: "u1", username: "sara" } }) },
    { status: 200, body: JSON.stringify({ ticket: "a b&c=d/é" }) },
    { status: 200, body: JSON.stringify({ user: { id: "u2", username: "x", display_name: "X" } }) },
    { status: 200, body: JSON.stringify({ token: "", user: { id: "u1" } }) },
    { status: 200, body: JSON.stringify({ token: "t1", user: { id: "" } }) },
    { status: 200, body: "not json" },
    { status: 200, body: "[1,2]" },
    { status: 200, body: "\ufeff" + JSON.stringify({ ticket: "bom" }) },
    { status: 201, body: JSON.stringify({ token: "t", user: { id: "u" }, ticket: "x" }) },
    { status: 401, body: JSON.stringify({ error: "Token revoked" }) },
    { status: 401, body: "" },
    { status: 403, body: JSON.stringify({ error: "" }) },
    { status: 500, body: JSON.stringify({ error: "Boom", token: "t", user: { id: "u" }, ticket: "x" }) },
    { status: 204 },
    { throws: "fetch failed" },
    { throws: "The operation was aborted due to timeout" },
    { status: 200, bodyThrows: true },
  ];
  const calls: Array<{ name: string; run: (api: BrawlbackServerApi) => Promise<unknown> }> = [
    { name: "createSession", run: (api) => api.createSession('co"de\u2028', "verifier") },
    { name: "createTestSession", run: (api) => api.createTestSession(2) },
    { name: "createTestSessionNamed", run: (api) => api.createTestSession(1.5, "Näme") },
    { name: "createTestSessionEmptyName", run: (api) => api.createTestSession(3, "") },
    { name: "profile", run: (api) => api.profile("tok") },
    { name: "deleteSession", run: (api) => api.deleteSession("tok") },
    { name: "socketUrl", run: (api) => api.socketUrl("tok") },
  ];
  const servers = ["wss://mm.brawlback.gg", "ws://127.0.0.1:18590/x?y=1", "wss://localhost:9000"];
  const out = [];
  for (const server of servers) {
    for (const call of calls) {
      for (const answer of answers) {
        const requests: unknown[] = [];
        const fetchFn = (async (input: string, init?: RequestInit) => {
          requests.push({
            url: String(input),
            method: init?.method ?? "GET",
            headers: Object.entries((init?.headers ?? {}) as Record<string, string>),
            body: init?.body ?? null,
            timeout: init?.signal ? true : false,
          });
          if (answer.throws) {
            throw new TypeError(answer.throws);
          }
          if (answer.bodyThrows) {
            return new Response(
              new ReadableStream({
                start(c) {
                  c.error(new TypeError("terminated"));
                },
              }),
              { status: answer.status },
            );
          }
          return new Response(answer.body ?? null, { status: answer.status });
        }) as typeof fetch;
        const api = new BrawlbackServerApi(server, fetchFn, server.includes("9000") ? "UA/1" : undefined);
        let result: unknown;
        try {
          const value = await call.run(api);
          result = { ok: value === undefined ? "undefined" : value };
        } catch (err) {
          const e = err as Error & { why?: string };
          result = { error: e.message, class: e.constructor.name, why: e.why ?? null };
        }
        out.push({ server, call: call.name, answer, requests, result });
      }
    }
  }
  return out;
}

type WsScenario = {
  name: string;
  /** How the server answers the upgrade. */
  answer: "upgrade" | "bad-accept" | "404" | "silent" | "none";
  /** Hex sent with the handshake's answer. */
  head?: string;
  /** Hex sent once the client's "hello" came, then what the server does. */
  afterHello?: string;
  thenDrop?: boolean;
  path?: string;
  url?: string;
  timeoutMs?: number;
};

const text = (s: string, fin = true, op = 1) =>
  encodeFrame(op, Buffer.from(s), false)
    .toString("hex")
    .replace(/^../, (b) => (fin ? b : (parseInt(b, 16) & 0x7f).toString(16).padStart(2, "0")));

const wsScenarios: WsScenario[] = [
  {
    name: "messages",
    answer: "upgrade",
    head: text("a"),
    afterHello:
      encodeFrame(9, Buffer.from("p"), false).toString("hex") +
      text("he", false) +
      text("llo", true, 0) +
      encodeFrame(2, Buffer.from("bin"), false).toString("hex") +
      text("\u00e9\u2028") +
      encodeFrame(8, Buffer.from([3, 232, 0x6f, 0x6b]), false).toString("hex"),
  },
  { name: "client closes", answer: "upgrade" },
  { name: "server drops", answer: "upgrade", afterHello: text("bye"), thenDrop: true },
  { name: "frame too long", answer: "upgrade", afterHello: "817f0000000000500000" },
  { name: "invalid utf8", answer: "upgrade", afterHello: "8104ff61e282" },
  { name: "close without code", answer: "upgrade", afterHello: "8800" },
  { name: "unknown opcode ignored", answer: "upgrade", afterHello: "830178" + text("after") },
  { name: "path and query", answer: "upgrade", path: "/v1/ws?ticket=a+b%26c" },
  { name: "bad accept", answer: "bad-accept" },
  { name: "404", answer: "404" },
  { name: "silent", answer: "silent", timeoutMs: 300 },
  { name: "closed at once", answer: "none" },
  { name: "not ws", answer: "none", url: "http://127.0.0.1:1/" },
  { name: "nothing listens", answer: "none", url: "ws://127.0.0.1:<port>/" },
];

async function wsRun(s: WsScenario) {
  const got: unknown[] = [];
  let request = "";
  let ended = false;
  const server = net.createServer((socket) => {
    let buffer = Buffer.alloc(0);
    let upgraded = false;
    socket.on("data", (chunk) => {
      buffer = Buffer.concat([buffer, chunk]);
      if (!upgraded) {
        const end = buffer.indexOf("\r\n\r\n");
        if (end < 0) {
          return;
        }
        request = buffer.subarray(0, end + 4).toString("latin1");
        buffer = buffer.subarray(end + 4);
        upgraded = true;
        const key = /Sec-WebSocket-Key: (.*)\r\n/.exec(request)?.[1] ?? "";
        request = request.replace(key, "<key>").replace(/127\.0\.0\.1:\d+/, "127.0.0.1:<port>");
        const accept = require("crypto")
          .createHash("sha1")
          .update(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
          .digest("base64");
        if (s.answer === "silent") {
          return;
        }
        if (s.answer === "none") {
          socket.destroy();
          return;
        }
        if (s.answer === "404") {
          socket.write("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
          return;
        }
        const head = `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${
          s.answer === "bad-accept" ? "x" + accept : accept
        }\r\n\r\n`;
        socket.write(Buffer.concat([Buffer.from(head, "latin1"), Buffer.from(s.head ?? "", "hex")]));
      }
      const { frames, rest } = decodeFrames(buffer);
      buffer = rest;
      for (const frame of frames) {
        got.push({ fin: frame.fin, opcode: frame.opcode, payload: frame.payload.toString("hex") });
        if (frame.opcode === 1 && frame.payload.toString() === "hello") {
          if (s.afterHello) {
            socket.write(Buffer.from(s.afterHello, "hex"));
          }
          if (s.thenDrop) {
            setTimeout(() => socket.destroy(), 50);
          }
        }
      }
    });
    socket.on("end", () => {
      ended = true;
      socket.end();
    });
    socket.on("error", () => undefined);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as net.AddressInfo).port;
  let url = s.url ?? `ws://127.0.0.1:${port}${s.path ?? "/v1/ws"}`;
  if (url.includes("<port>")) {
    const free = net.createServer();
    await new Promise<void>((resolve) => free.listen(0, "127.0.0.1", resolve));
    const freePort = (free.address() as net.AddressInfo).port;
    await new Promise((resolve) => free.close(resolve));
    url = url.replace("<port>", String(freePort));
  }
  const messages: string[] = [];
  const closes: string[] = [];
  let opened: unknown;
  try {
    const ws = await openWebSocket(
      url,
      { onMessage: (m) => messages.push(m), onClose: (r) => closes.push(r) },
      s.timeoutMs,
    );
    opened = { ok: true };
    const sent = ws.send("hello");
    await new Promise((resolve) => setTimeout(resolve, 400));
    if (closes.length === 0) {
      ws.close();
    }
    opened = { ok: true, sent, sendAfter: ws.send("late") };
    await new Promise((resolve) => setTimeout(resolve, 150));
  } catch (err) {
    opened = { error: (err as Error).message.replace(/127\.0\.0\.1:\d+/, "127.0.0.1:<port>") };
  }
  server.close();
  return { name: s.name, scenario: s, opened, request, got, ended, messages, closes };
}

async function main() {
  const out = {
    httpBase: urls.map((u) => ({ url: u, base: attempt(() => httpBase(u)), local: attempt(() => isLocalServer(u)) })),
    accounts: accounts.map((a) => ({ value: a, account: attempt(() => accountFrom(a)) })),
    encode: [0, 1, 125, 126, 127, 65535, 65536, 70000].map((n) => ({
      length: n,
      opcode: n % 3,
      head: encodeFrame(n % 3, Buffer.alloc(n, 0x62), false)
        .subarray(0, n < 126 ? 2 : n < 65536 ? 4 : 10)
        .toString("hex"),
    })),
    decode: frameInputs.flatMap((hex) =>
      [4 * 1024 * 1024, 3, 0].map((max) => {
        const r = attempt(() => decodeFrames(Buffer.from(hex, "hex"), max));
        return {
          hex,
          max,
          frames:
            "ok" in r
              ? r.ok.frames.map((f) => ({ fin: f.fin, opcode: f.opcode, payload: f.payload.toString("hex") }))
              : null,
          rest: "ok" in r ? r.ok.rest.length : null,
          error: "error" in r ? r.error : null,
        };
      }),
    ),
    server: await serverCalls(),
    ws: [] as unknown[],
  };
  for (const s of wsScenarios) {
    out.ws.push(await wsRun(s));
  }
  console.log(JSON.stringify(out, null, 1));
}

void main();
