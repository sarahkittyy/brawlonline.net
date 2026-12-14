/**
 * What src/social's client makes of a stream: its state (as the page gets it) and its events after each step of a
 * fixed run against a plain TCP server on this computer, how long it waited before each reconnect and what it
 * logged, for
 * crates/social (tests/stream.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/stream.golden.ts > src-tauri/crates/social/tests/golden/stream.json
 *
 * `Math.random` is 0.5 and the clock stands still; an invite's id (random) is written `<id>`, a value that is
 * `undefined` as the page's bridge writes it.
 */
import electronLog from "electron-log";
import { mkdtemp, rm, writeFile } from "fs/promises";
import net from "net";
import os from "os";
import path from "path";

import { identityPublic, kxPublic, sessionGroup, signKx, toHex } from "../../../../../src/social/crypto";
import { IDENTITY_FILE } from "../../../../../src/social/shared_files";
import { SocialClient } from "../../../../../src/social/social_client";
import type { SocialEvent } from "../../../../../src/social/types";

const uid = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, BOB, CAROL, DAVE, ERIN, FRED] = ["a", "b", "c", "d", "e", "f"].map(uid);
const NOW = 1_765_000_000_000;

function member(id: string, name: string, code: string, more: Record<string, unknown> = {}) {
  const seed = new Uint8Array(32).fill(id.charCodeAt(0));
  const kx = kxPublic(new Uint8Array(32).fill(id.charCodeAt(0) + 1));
  return {
    uid: id,
    displayName: name,
    connectCode: code,
    idKey: toHex(identityPublic(seed)),
    kx: toHex(kx),
    kxSig: toHex(signKx(seed, sessionGroup(id), kx)),
    ...more,
  };
}

type Refusal = { status: number; headers?: Record<string, string>; body: string };
type Step = {
  name: string;
  /** Answers for the next requests for the stream, before anything else of the step. */
  refuse?: Refusal[];
  /** `connect`, `disconnect`, `close` (the server ends the stream) or nothing. */
  act?: "connect" | "disconnect" | "close";
  /** Pieces pushed to the stream, each written on its own (hex). */
  push?: string[];
  settleMs?: number;
};

const hex = (s: string | Buffer) => Buffer.from(s).toString("hex");
const data = (ev: unknown) => hex(`data: ${JSON.stringify(ev)}\n\n`);
/** Cut into pieces at these byte offsets. */
const cut = (s: string, ...at: number[]) => {
  const b = Buffer.from(s);
  const out: string[] = [];
  let from = 0;
  for (const to of [...at, b.length]) {
    out.push(b.subarray(from, to).toString("hex"));
    from = to;
  }
  return out;
};

const ICON = "0123456789abcdef0123";
const bob = member(BOB, "bob", "BO#7", {
  country: "se",
  main: "fox",
  mainIcon: ICON,
  mainIconLabel: "  Tournament   winner​ ",
  badges: [
    { icon: ICON, label: "Champion", places: ["chat", "nowhere", "online"] },
    { icon: "nope" },
    { icon: "ffffffffffffffffffff", label: "", places: "all" },
    null,
  ],
});
const carol = member(CAROL, "  Cärol \u{1f600}  x ", "ca#1", {
  country: "zz",
  main: "<img>",
  mainIconLabel: "no icon",
});
const room = { code: "KFQB", players: 2, openSlots: 2, mode: "teams", status: "waiting", joinable: true, twos: true };
const modsRoom = { code: "PXPH", game: "REX  Raturdays\u0007 TE", players: 1, open: 3, joinable: true, extra: 1 };
const chatLine = (
  id: unknown,
  who: ReturnType<typeof member>,
  text: unknown,
  at: unknown = "2026-12-02T20:00:00Z",
) => ({
  id,
  uid: who.uid,
  displayName: who.displayName,
  connectCode: who.connectCode,
  main: "marth",
  text,
  at,
});
const welcome = {
  type: "welcome",
  you: ME,
  online: [bob, carol, member(ME, "me", "ME#1"), { uid: DAVE }, null, 5, member(ERIN, "​", "ER#1")],
  room,
  modsRoom,
  queue: { state: "searching", mode: "twos", since: "2026-12-02T19:59:00+01:00", partner: bob },
  self: member(ME, "me", "ME#1", { main: "marth", badges: [{ icon: ICON }] }),
  chat: [
    chatLine(1, bob, "first"),
    chatLine(2, bob, "  second   line‮ "),
    chatLine(2, bob, "same id"),
    chatLine(0, bob, "zero"),
    chatLine(3.5, bob, "fraction"),
    chatLine(4, bob, "bad time", "yesterday"),
    chatLine(5, bob, "date only", "2026-12-02"),
    chatLine(6, bob, 7),
    chatLine("7", bob, "text id"),
    chatLine(8, bob, "millis", "2026-12-02T20:00:00.123456Z"),
  ],
};
const welcomeText = `: hello\n\ndata: ${JSON.stringify({ type: "online", member: bob })}\n\ndata: ${JSON.stringify(
  welcome,
)}\n\n`;

const events: unknown[] = [
  { type: "online", member: member(DAVE, "dave", "DAVE#1234", { country: "gb-eng", main: "random" }) },
  { type: "online", member: member(ERIN, "e".repeat(300), "TOOLONG#1") },
  { type: "online", member: { ...member(FRED, "fred", "FR#1"), kx: "zz" } },
  { type: "offline", uid: CAROL },
  { type: "offline", uid: "nope" },
  { type: "room", room: { ...room, players: 5 } },
  { type: "room", room: { ...room, status: "in-game", joinable: false, twos: 1 } },
  { type: "mods-room", room: { ...modsRoom, game: "x".repeat(70) } },
  { type: "mods-room", room: { ...modsRoom, game: "Brawl Minus", open: 0, joinable: false } },
  {
    type: "queue",
    queue: {
      state: "playing",
      mode: "ranked",
      opponents: [member(DAVE, "dave", "DA#1"), 5, bob, carol, member(ERIN, "erin", "ER#1")],
      game: 3,
      wins: [2, 1],
      liveId: "0123456789AB",
    },
  },
  { type: "invite", from: BOB, kind: "room", room },
  { type: "invite", from: DAVE, kind: "mods", room: modsRoom },
  { type: "invite", from: DAVE, kind: "direct", connectCode: "DAVE#1234" },
  { type: "invite", from: ERIN, kind: "direct", connectCode: "" },
  { type: "invite-answer", by: BOB, kind: "room", accept: false, connectCode: "BO#7" },
  { type: "invite-answer", by: BOB, kind: "duel", accept: true, connectCode: "BO#7" },
  { type: "invite-answer", by: BOB, kind: "direct", accept: 1, connectCode: "BO#7" },
  { type: "friends", change: "request", player: { ...member(DAVE, "dave", "DA#2"), since: "2026-11-14T00:00:00Z" } },
  { type: "friends", change: "accepted", player: { ...member(CAROL, "carol", "CA#1"), since: "not a time" } },
  { type: "friends", change: "request", player: { ...member(ME, "me", "ME#1"), since: "2026-11-14T00:00:00Z" } },
  { type: "chat", line: chatLine(9, bob, "ninth") },
  { type: "chat", line: chatLine(1, bob, "first again") },
  { type: "chat-delete", id: 2 },
  { type: "chat-delete", id: "1" },
  { type: "rooms", patch: { online: 9 } },
  { type: "rooms", full: { online: 2, rooms: [{ code: "BBBB" }], friendRooms: [{ code: "FFFF" }], toString: 1 } },
  { type: "live", full: { games: [{ id: "a" }] } },
  {
    type: "search-found",
    pair: 3,
    mode: "ranked",
    game: "rex-0.5",
    opponent: { uid: BOB, displayName: "bob", connectCode: "BO#7", x: 1 },
  },
  { type: "search-ended" },
  { type: "account" },
  { type: "no such thing" },
  null,
  [1, 2],
  "text",
];

const steps: Step[] = [
  {
    name: "three refusals, then a stream that says nothing yet",
    refuse: [
      { status: 500, body: JSON.stringify({ error: { message: "boom" } }) },
      { status: 503, headers: { "retry-after": "7" }, body: "busy" },
      { status: 502, headers: { "retry-after": "soon" }, body: JSON.stringify({ error: { message: { a: 1 } } }) },
      { status: 429, headers: { "retry-after": "0.25" }, body: "" },
      { status: 500, body: "null" },
    ],
    act: "connect",
  },
  { name: "a welcome in pieces, after a comment and an event too early", push: cut(welcomeText, 1, 9, 300, 301, 1234) },
  { name: "events", push: events.map(data), settleMs: 400 },
  {
    name: "line endings and data lines",
    push: [
      hex(`data: {"type":"room",\r\ndata:"room":null}\r\n\r\n`),
      hex(`event: x\rdata:{"type":"mods-room","room":null}\r\rdata: {"type":"queue","queue":null}\r`),
      hex(`\ndata: {"type":"chat-delete","id":9}\n\ndata: {"type":"queue"`),
    ],
  },
  {
    name: "a change to the room list, two seconds after the first",
    push: [data({ type: "rooms", patch: { online: 5 } })],
    settleMs: 2600,
  },
  { name: "the server ends the stream", act: "close" },
  { name: "a welcome from an older server", push: [data({ type: "welcome", you: ME, online: [bob] })] },
  { name: "a welcome for another account", push: [data({ type: "welcome", you: BOB, online: [] })] },
  { name: "the first event is not a welcome", push: [data({ type: "banned" }), data({ type: "welcome", you: ME })] },
  { name: "another launcher takes over", push: [data({ type: "replaced" }), data({ type: "account" })] },
  { name: "connecting again: the session is not good", refuse: [{ status: 401, body: "{}" }], act: "connect" },
  {
    name: "connecting again: refused with a reason",
    refuse: [{ status: 403, body: JSON.stringify({ error: { code: "banned", message: "Banned until Friday." } }) }],
    act: "connect",
  },
  {
    name: "connecting again: refused with a reason that is a number",
    refuse: [{ status: 400, body: JSON.stringify({ error: { message: 5 } }) }],
    act: "connect",
  },
  { name: "connecting again: refused without a reason", refuse: [{ status: 400, body: "<html>" }], act: "connect" },
  {
    name: "connecting again: a stream",
    act: "connect",
    push: [data({ type: "welcome", you: ME, online: [bob], room })],
  },
  { name: "banned", push: [data({ type: "banned" })] },
  { name: "disconnected", act: "disconnect" },
];

async function main() {
  Math.random = () => 0.5;
  // The log's lines are part of the answer (and must not go to the output).
  const logs: string[] = [];
  electronLog.transports.console.level = false;
  electronLog.transports.file.level = false;
  const capture = (message: { level: string; scope?: string; data: unknown[] }) => {
    logs.push(`${message.level} (${message.scope ?? ""}) ${message.data.map(String).join(" ")}`);
  };
  (electronLog.transports as unknown as Record<string, unknown>).capture = Object.assign(capture, { level: "silly" });
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-stream-"));
  await writeFile(path.join(dir, IDENTITY_FILE), `${"0123456789abcdef".repeat(4)}\n`);
  const refusals: Refusal[] = [];
  let stream: net.Socket | undefined;
  const friends = {
    friends: [{ ...member(CAROL, "carol", "CA#1"), since: "2026-11-01T00:00:00Z" }],
    incoming: [{ ...member(DAVE, "dave", "DA#2"), since: "2026-11-14T00:00:00Z", main: "fox" }],
    outgoing: [],
  };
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
        const [line, ...headers] = buf.subarray(0, end).toString("latin1").split("\r\n");
        const length = Number(headers.find((h) => /^content-length:/i.test(h))?.split(":")[1] ?? 0);
        if (buf.length < end + 4 + length) {
          return;
        }
        buf = buf.subarray(end + 4 + length);
        const [method, target] = line.split(" ");
        const answer = (status: number, more: Record<string, string>, text: string) =>
          socket.write(
            `HTTP/1.1 ${status} Status\r\n${Object.entries(more)
              .map(([k, v]) => `${k}: ${v}\r\n`)
              .join("")}content-length: ${Buffer.byteLength(text)}\r\n\r\n${text}`,
          );
        if (target === "/v1/social/stream") {
          const refusal = refusals.shift();
          if (refusal) {
            answer(refusal.status, refusal.headers ?? {}, refusal.body);
          } else {
            socket.write("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n");
            stream = socket;
          }
        } else if (target === "/v1/friends") {
          answer(200, {}, JSON.stringify(friends));
        } else if (method === "POST") {
          socket.write("HTTP/1.1 204 No Content\r\n\r\n");
        } else {
          answer(404, {}, JSON.stringify({ error: { code: "not_found", message: "Not found" } }));
        }
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as net.AddressInfo).port;

  const sleeps: number[] = [];
  const client = new SocialClient({
    baseUrl: `http://127.0.0.1:${port}`,
    userAgent: "test",
    getToken: async () => "token",
    onlineDir: () => dir,
    now: () => NOW,
    sleep: async (ms) => {
      sleeps.push(ms);
    },
  });
  const seen: SocialEvent[] = [];
  client.onEvent((e) => seen.push(e));
  const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
  const written = (v: unknown) =>
    JSON.stringify(v, (key, value) =>
      value === undefined
        ? { $ppo: "undefined" }
        : key === "id" && typeof value === "string" && /^[0-9a-f-]{36}$/.test(value)
        ? "<id>"
        : value,
    );

  const out: unknown[] = [];
  for (const step of steps) {
    refusals.push(...(step.refuse ?? []));
    if (step.act === "connect") {
      await client.connect(ME);
    } else if (step.act === "disconnect") {
      client.disconnect();
    } else if (step.act === "close") {
      stream?.end("0\r\n\r\n");
      stream = undefined;
    }
    await wait(150);
    for (const piece of step.push ?? []) {
      const bytes = Buffer.from(piece, "hex");
      stream!.write(Buffer.concat([Buffer.from(`${bytes.length.toString(16)}\r\n`), bytes, Buffer.from("\r\n")]));
      await wait(10);
    }
    await wait(step.settleMs ?? 150);
    out.push({
      ...step,
      state: written(client.getState()),
      keys: Object.keys(client.getState()),
      events: written(seen),
      sleeps: [...sleeps],
      logs: [...logs],
    });
  }
  client.disconnect();
  await wait(50);
  server.close();
  await rm(dir, { recursive: true, force: true });
  process.stdout.write(`${JSON.stringify({ steps: out }, null, 1)}\n`);
  process.exit(0);
}

void main();
