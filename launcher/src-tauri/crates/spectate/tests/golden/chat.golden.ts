/**
 * What src/spectate's SpectatorChat does in a fixed run against a plain TCP server on this computer: after each step
 * the files it wrote for Dolphin (as JSON text), the Spectators lists, the ignore list's changes, its requests as
 * their lines arrived (over a named pipe: fetchOver), and its log lines, for crates/spectate (tests/chat_golden.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/chat.golden.ts > src-tauri/crates/spectate/tests/golden/chat.json
 */
import electronLog from "electron-log";
import net from "net";
import os from "os";
import path from "path";

import { SpectatorChat } from "../../../../../src/spectate/spectator_chat";

/**
 * Node's own fetch with its connections made to `pipe` (a named pipe, a Unix socket elsewhere), whatever address the
 * URL has: this computer's TCP loopback fails at times while other work fills it (`connect ETIMEDOUT 127.0.0.1` after
 * 0.3 s), and a pipe does not. The requests are the bytes Node's fetch writes to any connection.
 */
async function fetchOver(pipe: string): Promise<typeof fetch> {
  // The class of Node's own dispatcher: its undici is no module a script can import. It is there after a first fetch.
  await fetch("data:,");
  const globalDispatcher = (globalThis as unknown as Record<symbol, object>)[Symbol.for("undici.globalDispatcher.1")];
  const Dispatcher = globalDispatcher.constructor as new (options: unknown) => unknown;
  const dispatcher = new Dispatcher({ connect: { socketPath: pipe } });
  return (input, init) => fetch(input, { ...init, dispatcher } as RequestInit);
}
const pipeName = (name: string) =>
  process.platform === "win32"
    ? `\\\\.\\pipe\\${name}-${process.pid}`
    : path.join(os.tmpdir(), `${name}-${process.pid}.sock`);
const PORT = 4321;

const uid = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, BOB, CAROL] = ["a", "b", "c"].map(uid);
const STREAM = "3fa9c0d1e2b4";
const OTHER = "0123456789ab";

const line = (id: unknown, who: string, displayName: unknown, text: unknown, more: Record<string, unknown> = {}) => ({
  id,
  uid: who,
  displayName,
  connectCode: `${String(displayName).slice(0, 3).toUpperCase()}#1`,
  text,
  at: "2026-11-15T20:00:00.000Z",
  ...more,
});

type Reply = { status: number; body: string | null };
type Act =
  | { do: "start"; account: string; stream: string; count?: unknown }
  | { do: "stop" | "end" | "refresh" | "flush" }
  | { do: "events"; stream: string; evs: unknown[] }
  | { do: "outbox"; outbox?: unknown }
  | {
      do: "set";
      open?: boolean;
      disabled?: boolean;
      hidden?: "ok" | "throw" | "reject";
      writeFails?: boolean;
      listFails?: boolean;
      setHiddenFails?: boolean;
      token?: string | null;
    };
type Step = { name: string; replies?: Reply[]; act: Act };

const json = (status: number, body: unknown): Reply => ({ status, body: JSON.stringify(body) });
const out = (run: unknown, ...items: unknown[]) => ({ do: "outbox" as const, outbox: { run, out: items } });
const send = (seq: unknown, text: unknown, stream: unknown = STREAM) => ({ seq, stream, send: text });

const welcome = {
  type: "welcome",
  you: ME,
  stream: { id: STREAM, spectators: 2 },
  chat: [
    line(1, BOB, "bob", "hi all"),
    line(1, BOB, "bob", "the same id"),
    line(1.5, BOB, "bob", "a fraction"),
    line("2", BOB, "bob", "a text id"),
    line(2, BOB, "bob", 7),
    line(3, 5 as unknown as string, "bob", "a uid that is a number"),
    line(4, BOB, null, "no name"),
    line(5, CAROL, "Cärol \u{1f600}", 'ねこ "quoted" \\ </script>', { connectCode: 5 }),
    null,
    "text",
    [],
    line(-0, BOB, "bob", "minus zero"),
    line(1e21, BOB, "bob", "large"),
  ],
  spectators: [
    { uid: BOB, displayName: "bob", connectCode: "BOB#1" },
    { uid: ME, displayName: "me", connectCode: "ME#1" },
    { uid: CAROL, displayName: "carol" },
    { uid: CAROL, displayName: "carol", connectCode: 5 },
    { uid: 5, displayName: "five" },
    { uid: "x" },
    null,
    "text",
    0,
  ],
};

const steps: Step[] = [
  { name: "an event before any stream", act: { do: "events", stream: STREAM, evs: [welcome] } },
  { name: "an outbox before any stream", act: out("r0", send(1, "early")) },
  { name: "flushed with nothing to write", act: { do: "flush" } },
  { name: "stopped while not started", act: { do: "stop" } },
  { name: "ended while not started", act: { do: "end" } },
  { name: "started while Dolphin is not open", act: { do: "set", open: false } },
  { name: "started", act: { do: "start", account: ME, stream: STREAM, count: 1 } },
  { name: "Dolphin opens", act: { do: "set", open: true } },
  { name: "flushed", act: { do: "flush" } },
  { name: "flushed again", act: { do: "flush" } },
  { name: "started again with the same", act: { do: "start", account: ME, stream: STREAM, count: 9 } },
  { name: "the welcome", act: { do: "events", stream: STREAM, evs: [welcome] } },
  {
    name: "lines, some again, some not lines, and what is no chat event",
    act: {
      do: "events",
      stream: STREAM,
      evs: [
        { type: "chat", line: line(6, BOB, "bob", "nice") },
        { type: "chat", line: line(6, BOB, "bob", "nice") },
        { type: "chat", line: line(1, BOB, "bob", "hi all") },
        { type: "chat" },
        { type: "chat", line: null },
        { type: "chat", line: [line(7, BOB, "bob", "in a list")] },
        { type: "chat", line: { ...line(7, BOB, "bob", "x"), text: undefined } },
        { type: "chunk", game: 1, i: 0, b: "" },
        { type: "game", game: 1, uid: "00" },
        { type: "over" },
        { type: "Chat", line: line(8, BOB, "bob", "x") },
        {},
        null,
        5,
        "chat",
        [],
        true,
      ],
    },
  },
  {
    name: "another stream's line",
    act: { do: "events", stream: OTHER, evs: [{ type: "chat", line: line(9, BOB, "bob", "elsewhere") }] },
  },
  {
    name: "who watches changes",
    act: {
      do: "events",
      stream: STREAM,
      evs: [{ type: "spectators", count: 5, names: [{ uid: BOB, displayName: "bob", connectCode: "" }] }],
    },
  },
  {
    name: "a count that is no whole number, names that are no list",
    act: { do: "events", stream: STREAM, evs: [{ type: "spectators", count: 2.5, names: { 0: { uid: BOB } } }] },
  },
  { name: "a count alone", act: { do: "events", stream: STREAM, evs: [{ type: "spectators", count: 0 }] } },
  { name: "names alone", act: { do: "events", stream: STREAM, evs: [{ type: "spectators", names: [] }] } },
  {
    name: "a welcome again, with lines shown and new, and no names",
    act: {
      do: "events",
      stream: STREAM,
      evs: [
        {
          type: "welcome",
          you: 5,
          stream: "text",
          chat: [line(6, BOB, "bob", "nice"), line(10, BOB, "bob", "new")],
          spectators: null,
        },
        { type: "welcome", stream: { spectators: "3" }, chat: "no list" },
        { type: "welcome", stream: null },
        { type: "welcome", stream: { spectators: 7 }, you: BOB },
      ],
    },
  },
  // ------------------------------------------------------------ what was typed
  { name: "a line sent", act: out("r1", send(1, "gg")) },
  { name: "its echo", act: { do: "events", stream: STREAM, evs: [{ type: "chat", line: line(100, ME, "me", "gg") }] } },
  { name: "the same outbox again", act: out("r1", send(1, "gg")) },
  { name: "another run counts from 1", act: out("r2", send(1, 'héllo \u{1f600} "q" \\')) },
  {
    name: "several, out of order, some not to do",
    act: out(
      "r2",
      send(4, "four"),
      send(2, "two"),
      null,
      5,
      "text",
      [],
      send(1, "one again"),
      send(3.5, "a fraction"),
      send("5", "a text seq"),
      { stream: STREAM, send: "no seq" },
      send(3, "three"),
      send(3, "three again"),
    ),
  },
  { name: "typed for another game", act: out("r2", send(5, "late", OTHER), send(6, "no stream", undefined)) },
  { name: "what is sent is no text", act: out("r2", { seq: 7, stream: STREAM, send: 5 }, { seq: 8, stream: STREAM }) },
  {
    name: "refused with a message",
    replies: [json(429, { error: { code: "busy", message: "Chat is busy. Try again in a moment." } })],
    act: out("r2", send(9, "hello")),
  },
  {
    name: "refused with a message that is a number, an object, null, and none",
    replies: [
      json(400, { error: { message: 5 } }),
      json(400, { error: { message: { a: [1, null] } } }),
      json(403, { error: { message: null } }),
      json(500, { error: "text" }),
      json(502, "text"),
      json(503, null),
      { status: 404, body: "<html>" },
      { status: 500, body: null },
      json(400, { error: { message: false } }),
      json(400, { error: { message: "" } }),
    ],
    act: out("r2", ...Array.from({ length: 10 }, (_, i) => send(10 + i, `refused ${i}`))),
  },
  {
    name: "answered with no line, another's line, a line twice, no body",
    replies: [
      json(200, {}),
      json(200, { line: line(200, BOB, "bob", "not what was sent") }),
      json(200, { line: line(200, ME, "me", "the same id again") }),
      { status: 200, body: null },
      { status: 204, body: null },
      json(200, null),
      json(200, [1]),
      json(201, { line: line(201, ME, "me", "created") }),
    ],
    act: out("r2", ...Array.from({ length: 8 }, (_, i) => send(20 + i, `answered ${i}`))),
  },
  { name: "the server lets go without an answer", replies: [{ status: 0, body: null }], act: out("r2", send(30, "x")) },
  { name: "not logged in", act: { do: "set", token: null } },
  { name: "sent while not logged in", act: out("r2", send(31, "x")) },
  { name: "an empty token", act: { do: "set", token: "" } },
  { name: "sent with an empty token", act: out("r2", send(32, "x")) },
  { name: "logged in again", act: { do: "set", token: "token-of-the-session" } },
  // ------------------------------------------------------------ outboxes that are none
  { name: "no outbox", act: { do: "outbox" } },
  { name: "null", act: { do: "outbox", outbox: null } },
  { name: "zero", act: { do: "outbox", outbox: 0 } },
  { name: "a text", act: { do: "outbox", outbox: "r2" } },
  { name: "a list", act: { do: "outbox", outbox: [send(40, "x")] } },
  { name: "a run that is no text", act: out(5, send(40, "x")) },
  { name: "no run", act: { do: "outbox", outbox: { out: [send(40, "x")] } } },
  { name: "items that are no list", act: { do: "outbox", outbox: { run: "r2", out: { 0: send(40, "x") } } } },
  { name: "no items", act: out("r2") },
  { name: "only old items", act: out("r2", send(1, "x"), send(32, "y")) },
  // ------------------------------------------------------------ ignoring and reporting
  { name: "ignored", act: out("r2", { seq: 40, stream: STREAM, hide: BOB, hidden: true }) },
  {
    name: "ignored again, and another",
    act: out(
      "r2",
      { seq: 41, stream: STREAM, hide: BOB, hidden: true },
      { seq: 42, stream: STREAM, hide: CAROL, hidden: true },
    ),
  },
  { name: "the ignore list changed elsewhere", act: { do: "refresh" } },
  {
    name: "not ignored any more; hidden that is not true",
    act: out(
      "r2",
      { seq: 43, stream: STREAM, hide: BOB, hidden: false },
      { seq: 44, stream: STREAM, hide: "anyone", hidden: "yes" },
      { seq: 45, stream: STREAM, hide: "someone" },
      { seq: 46, stream: STREAM, hide: 5, hidden: true },
    ),
  },
  { name: "the ignore list cannot be written", act: { do: "set", setHiddenFails: true } },
  {
    name: "ignored while it cannot be written",
    act: out("r2", { seq: 47, stream: STREAM, hide: BOB, hidden: true }, send(48, "after")),
  },
  { name: "the ignore list can be written again", act: { do: "set", setHiddenFails: false } },
  { name: "the ignore list cannot be read: the call throws", act: { do: "set", hidden: "throw" } },
  { name: "refreshed while it throws", act: { do: "refresh" } },
  { name: "flushed while it throws", act: { do: "flush" } },
  { name: "the ignore list cannot be read: the promise is rejected", act: { do: "set", hidden: "reject" } },
  { name: "refreshed while it is rejected", act: { do: "refresh" } },
  { name: "the ignore list can be read again", act: { do: "set", hidden: "ok" } },
  {
    name: "a line reported",
    replies: [{ status: 200, body: null }],
    act: out("r2", { seq: 50, stream: STREAM, report: 1 }),
  },
  {
    name: "reports of a notice, of no line, of what is no number; a refused one; one that fails",
    replies: [json(429, { error: { message: "You've reported a lot. Try again later." } }), { status: 0, body: null }],
    act: out(
      "r2",
      { seq: 51, stream: STREAM, report: 9 },
      { seq: 52, stream: STREAM, report: 99999 },
      { seq: 53, stream: STREAM, report: "1" },
      { seq: 54, stream: STREAM, report: 1.5 },
      { seq: 55, stream: STREAM, report: 2 },
      { seq: 56, stream: STREAM, report: 1 },
    ),
  },
  // ------------------------------------------------------------ the Spectators window
  { name: "scrolled before it was opened", act: out("r2", { seq: 60, stream: STREAM, list: "next" }) },
  { name: "opened", act: out("r2", { seq: 61, stream: STREAM, list: "first" }) },
  { name: "scrolled", act: out("r2", { seq: 62, stream: STREAM, list: "next" }) },
  { name: "scrolled to the end", act: out("r2", { seq: 63, stream: STREAM, list: "next" }) },
  { name: "scrolled past the end", act: out("r2", { seq: 64, stream: STREAM, list: "next" }) },
  {
    name: "a list word it does not know",
    act: out("r2", { seq: 65, stream: STREAM, list: "prev" }, { seq: 66, stream: STREAM, list: 1 }),
  },
  {
    name: "opened again: a page with a next that needs escaping, names twice, a count that is no number",
    replies: [
      json(200, {
        count: "many",
        spectators: [
          { uid: "u1", displayName: "one", connectCode: "O#1" },
          { uid: "u1", displayName: "one again", connectCode: "O#1" },
          { uid: "u2", displayName: "two" },
          { uid: 3, displayName: "three" },
          null,
        ],
        next: "a b&c/é?=#\u{1f600}'()*!~",
      }),
    ],
    act: out("r2", { seq: 67, stream: STREAM, list: "first" }),
  },
  {
    name: "its next page: names known already, no next",
    replies: [
      json(200, {
        count: 1,
        spectators: [
          { uid: "u2", displayName: "two" },
          { uid: "u9", displayName: "nine" },
        ],
      }),
    ],
    act: out("r2", { seq: 68, stream: STREAM, list: "next" }),
  },
  {
    name: "opened again: refused",
    replies: [json(403, { error: { code: "not_watching", message: "You aren't watching this game." } })],
    act: out("r2", { seq: 69, stream: STREAM, list: "first" }),
  },
  {
    name: "opened again: an answer that is no object",
    replies: [json(200, null)],
    act: out("r2", { seq: 70, stream: STREAM, list: "first" }),
  },
  {
    name: "opened again: names that are no list, a next that is a number",
    replies: [json(200, { spectators: "x", next: 5, count: 3 })],
    act: out("r2", { seq: 71, stream: STREAM, list: "first" }),
  },
  { name: "the list cannot be written", act: { do: "set", listFails: true } },
  {
    name: "opened while it cannot be written",
    act: out("r2", { seq: 72, stream: STREAM, list: "first" }, send(73, "after the list")),
  },
  { name: "the list can be written again", act: { do: "set", listFails: false } },
  // ------------------------------------------------------------ the file
  { name: "the file cannot be written", act: { do: "set", writeFails: true } },
  {
    name: "a line while it cannot be written",
    act: { do: "events", stream: STREAM, evs: [{ type: "chat", line: line(300, BOB, "bob", "lost?") }] },
  },
  { name: "flushed while it cannot be written", act: { do: "flush" } },
  { name: "the file can be written again", act: { do: "set", writeFails: false } },
  { name: "flushed after", act: { do: "flush" } },
  { name: "refreshed after", act: { do: "refresh" } },
  { name: "Disable Chat", act: { do: "set", disabled: true } },
  { name: "refreshed with Disable Chat", act: { do: "refresh" } },
  {
    name: "a line with Disable Chat",
    act: { do: "events", stream: STREAM, evs: [{ type: "chat", line: line(301, BOB, "bob", "unseen") }] },
  },
  { name: "Disable Chat off", act: { do: "set", disabled: false } },
  { name: "refreshed without Disable Chat", act: { do: "refresh" } },
  {
    name: "more lines than the file keeps",
    act: {
      do: "events",
      stream: STREAM,
      evs: Array.from({ length: 130 }, (_, i) => ({ type: "chat", line: line(1000 + i, BOB, "bob", `line ${i}`) })),
    },
  },
  { name: "a report of a line the file no longer has", act: out("r2", { seq: 80, stream: STREAM, report: 1 }) },
  { name: "the stream's end", act: { do: "end" } },
  { name: "the stream's end again", act: { do: "end" } },
  { name: "a line sent after the end", act: out("r2", send(81, "still sent")) },
  { name: "stopped", act: { do: "stop" } },
  { name: "an outbox after the stop", act: out("r2", send(82, "nobody")) },
  {
    name: "another stream, with a count that is a text",
    act: { do: "start", account: ME, stream: OTHER, count: "12" },
  },
  {
    name: "the old stream's event",
    act: { do: "events", stream: STREAM, evs: [{ type: "chat", line: line(400, BOB, "bob", "old") }] },
  },
  {
    name: "its own event",
    act: { do: "events", stream: OTHER, evs: [{ type: "chat", line: line(1, BOB, "bob", "a new chat") }] },
  },
  { name: "its list opened", act: out("r3", { seq: 1, stream: OTHER, list: "first" }) },
  {
    name: "the same stream as another account, with a count that is no number",
    act: { do: "start", account: BOB, stream: OTHER, count: "many" },
  },
  { name: "a count that is a list", act: { do: "start", account: ME, stream: STREAM, count: [3] } },
  { name: "a count that is an object", act: { do: "start", account: ME, stream: OTHER, count: {} } },
  { name: "no count", act: { do: "start", account: ME, stream: STREAM } },
  { name: "stopped at the end", act: { do: "stop" } },
];

async function main() {
  const logs: string[] = [];
  electronLog.transports.console.level = false;
  electronLog.transports.file.level = false;
  const capture = (message: { level: string; scope?: string; data: unknown[] }) => {
    logs.push(`${message.level} (${message.scope ?? ""}) ${message.data.map(String).join(" ")}`);
  };
  (electronLog.transports as unknown as Record<string, unknown>).capture = Object.assign(capture, { level: "silly" });

  const crowd = Array.from({ length: 450 }, (_, i) => ({ uid: `u${i}`, displayName: `n${i}`, connectCode: `C#${i}` }));
  const requests: { line: string; headers: string[]; body: string }[] = [];
  const replies: Reply[] = [];
  let nextServerId = 500;
  const server = net.createServer((socket) => {
    let buf = Buffer.alloc(0);
    socket.on("error", () => undefined);
    socket.on("data", (chunk: Buffer) => {
      buf = Buffer.concat([buf, chunk]);
      for (;;) {
        const end = buf.indexOf("\r\n\r\n");
        if (end < 0) {
          return;
        }
        const [first, ...headers] = buf.subarray(0, end).toString("latin1").split("\r\n");
        const length = Number(headers.find((h) => /^content-length:/i.test(h))?.split(":")[1] ?? 0);
        if (buf.length < end + 4 + length) {
          return;
        }
        const body = buf.subarray(end + 4, end + 4 + length).toString("utf8");
        buf = buf.subarray(end + 4 + length);
        requests.push({ line: first, headers, body });
        const [method, target] = first.split(" ");
        let reply = replies.shift();
        if (!reply) {
          if (method === "GET") {
            const u = new URL(`http://x${target}`);
            const after = Number(u.searchParams.get("after") ?? "0");
            const limit = Number(u.searchParams.get("limit"));
            const page = crowd.slice(after, after + limit);
            const next = after + limit < crowd.length ? String(after + limit) : null;
            reply = json(200, { count: crowd.length, spectators: page, next });
          } else if (target.endsWith("/chat")) {
            reply = json(200, { line: line(nextServerId++, ME, "me", JSON.parse(body).text) });
          } else {
            reply = { status: 200, body: null };
          }
        }
        if (reply.status === 0) {
          socket.destroy();
          return;
        }
        if (reply.body === null) {
          socket.write(
            reply.status === 204
              ? `HTTP/1.1 204 Status\r\n\r\n`
              : `HTTP/1.1 ${reply.status} Status\r\ncontent-length: 0\r\n\r\n`,
          );
        } else {
          socket.write(
            `HTTP/1.1 ${reply.status} Status\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(
              reply.body,
            )}\r\n\r\n${reply.body}`,
          );
        }
      }
    });
  });
  const pipe = pipeName("golden-spectate-chat");
  await new Promise<void>((resolve) => server.listen(pipe, resolve));
  const port = PORT;
  const piped = await fetchOver(pipe);

  const writes: string[] = [];
  const lists: string[] = [];
  const hiddenCalls: string[] = [];
  let hidden: string[] = [];
  let open = true;
  let disabled = false;
  let hiddenMode: "ok" | "throw" | "reject" = "ok";
  let writeFails = false;
  let listFails = false;
  let setHiddenFails = false;
  let token: string | null = "token-of-the-session";
  // Node's own fetch, counted: a run in which a request did not arrive is no golden file (below).
  let asked = 0;
  const counted: typeof fetch = (...args) => {
    asked += 1;
    return piped(...args);
  };
  const chat = new SpectatorChat({
    fetch: counted,
    baseUrl: `http://127.0.0.1:${port}`,
    userAgent: "brawl-online-launcher/0.2.44",
    getToken: async () => token ?? undefined,
    write: async (file) => {
      if (writeFails) {
        throw new Error("EBUSY: resource busy or locked, rename 'a' -> 'b'");
      }
      if (!open) {
        return false;
      }
      writes.push(JSON.stringify(file));
      return true;
    },
    writeList: async (list) => {
      if (listFails) {
        throw new Error("the list cannot be written");
      }
      lists.push(JSON.stringify(list));
      return true;
    },
    readHidden: () => {
      if (hiddenMode === "throw") {
        throw new Error("No Dolphin installation");
      }
      if (hiddenMode === "reject") {
        return Promise.reject(new Error("unreadable"));
      }
      return Promise.resolve([...hidden]);
    },
    setHidden: async (who, on) => {
      hiddenCalls.push(`${who} ${on}`);
      if (setHiddenFails) {
        throw new Error("the ignore list cannot be written");
      }
      hidden = on ? [...hidden.filter((u) => u !== who), who] : hidden.filter((u) => u !== who);
    },
    disabled: () => disabled,
  });
  const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

  const outSteps: unknown[] = [];
  const seen = { writes: 0, lists: 0, hiddenCalls: 0, requests: 0, logs: 0 };
  for (const step of steps) {
    replies.length = 0;
    replies.push(...(step.replies ?? []));
    const act = step.act;
    if (act.do === "start") {
      if ("count" in act) {
        chat.start(act.account, act.stream, act.count as number);
      } else {
        chat.start(act.account, act.stream);
      }
    } else if (act.do === "stop") {
      chat.stop();
    } else if (act.do === "end") {
      chat.end();
    } else if (act.do === "refresh") {
      chat.refresh();
    } else if (act.do === "flush") {
      await chat.flush();
    } else if (act.do === "events") {
      for (const ev of act.evs) {
        chat.onEvent(act.stream, ev);
      }
    } else if (act.do === "outbox") {
      await chat.onOutbox(act.outbox as never);
    } else {
      open = act.open ?? open;
      disabled = act.disabled ?? disabled;
      hiddenMode = act.hidden ?? hiddenMode;
      writeFails = act.writeFails ?? writeFails;
      listFails = act.listFails ?? listFails;
      setHiddenFails = act.setHiddenFails ?? setHiddenFails;
      token = act.token === undefined ? token : act.token;
    }
    await chat.flush();
    await wait(40);
    outSteps.push({
      name: step.name,
      replies: step.replies ?? [],
      act,
      // An outbox that is `undefined` has no key here.
      writes: writes.slice(seen.writes),
      lists: lists.slice(seen.lists),
      hiddenCalls: hiddenCalls.slice(seen.hiddenCalls),
      hidden: [...hidden],
      requests: requests.slice(seen.requests).map((r) => ({
        line: r.line,
        headers: r.headers.map((h) => h.replace(`127.0.0.1:${port}`, "127.0.0.1:<port>")),
        body: r.body,
      })),
      logs: logs.slice(seen.logs),
      unusedReplies: replies.length,
    });
    seen.writes = writes.length;
    seen.lists = lists.length;
    seen.hiddenCalls = hiddenCalls.length;
    seen.requests = requests.length;
    seen.logs = logs.length;
  }
  server.close();
  // A run in which a request did not arrive is no golden file.
  if (asked !== requests.length) {
    process.stderr.write(`${asked - requests.length} of ${asked} requests did not arrive: run it again\n`);
    process.exit(1);
  }
  process.stdout.write(`${JSON.stringify({ steps: outSteps }, null, 1)}\n`);
  process.exit(0);
}

void main();
