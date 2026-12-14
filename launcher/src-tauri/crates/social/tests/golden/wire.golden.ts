/**
 * What src/social's client really sends: every request of a fixed run against a plain TCP server on this computer,
 * as its lines arrived (the request line, the headers in order, the body), for crates/social (tests/social_client.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/wire.golden.ts > src-tauri/crates/social/tests/golden/wire.json
 *
 * What differs from run to run is written as a mark: the port (`<port>`), a session key or signature or sealed
 * message (`<hex N>`: N hex digits).
 */
import { mkdtemp, rm, writeFile } from "fs/promises";
import net from "net";
import os from "os";
import path from "path";

import { identityPublic, kxPublic, sessionGroup, signKx, toHex } from "../../../../../src/social/crypto";
import { IDENTITY_FILE } from "../../../../../src/social/shared_files";
import { SocialClient } from "../../../../../src/social/social_client";

const uid = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, BOB, CAROL, DAVE] = ["a", "b", "c", "d"].map(uid);
const SEED = "0123456789abcdef".repeat(4);
// A listed player with real keys.
const BOB_SEED = new Uint8Array(32).fill(0x11);
const BOB_KX_SECRET = new Uint8Array(32).fill(0x22);
const BOB_KX = kxPublic(BOB_KX_SECRET);
const BOB_KEYS = {
  idKey: toHex(identityPublic(BOB_SEED)),
  kx: toHex(BOB_KX),
  kxSig: toHex(signKx(BOB_SEED, sessionGroup(BOB), BOB_KX)),
};

type Req = { line: string; headers: string[]; body: string };

async function main() {
  const dir = await mkdtemp(path.join(os.tmpdir(), "golden-wire-"));
  await writeFile(path.join(dir, IDENTITY_FILE), `${SEED}\n`);
  const requests: Req[] = [];
  let push: ((s: string) => void) | undefined;
  const answers: Record<string, unknown> = {
    "GET /v1/friends": { friends: [], incoming: [], outgoing: [] },
    "GET /v1/me/ignores": { ignored: [], imported: false },
    "POST /v1/me/ignores/import": { ignored: [], imported: true },
    "POST /v1/social/invite": { kind: "direct" },
    [`PUT /v1/me/ignores/${CAROL}`]: { ignored: [CAROL], imported: true },
    [`DELETE /v1/me/ignores/${CAROL}`]: { ignored: [], imported: true },
    "POST /v1/friends/requests": {
      status: "sent",
      player: { uid: DAVE, displayName: "dave", connectCode: "DA#2", since: "2026-11-14T00:00:00Z" },
      friends: [],
      incoming: [],
      outgoing: [],
    },
    "POST /v1/social/chat": {
      line: { id: 9, uid: ME, displayName: "me", connectCode: "ME#1", text: "x", at: "2026-12-02T20:00:00Z" },
    },
    "GET /v1/social/chat": { lines: [], more: false },
  };
  const server = net.createServer((socket) => {
    let buf = Buffer.alloc(0);
    socket.on("error", () => undefined);
    socket.on("data", (data: Buffer) => {
      buf = Buffer.concat([buf, data]);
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
        const body = buf.subarray(end + 4, end + 4 + length).toString("utf8");
        buf = buf.subarray(end + 4 + length);
        requests.push({ line, headers, body });
        const [method, target] = line.split(" ");
        const pathname = target.split("?")[0];
        if (pathname === "/v1/social/stream") {
          socket.write("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n");
          push = (s) => socket.write(`${Buffer.byteLength(s).toString(16)}\r\n${s}\r\n`);
          continue;
        }
        const answer = answers[`${method} ${pathname}`];
        if (answer !== undefined) {
          const text = JSON.stringify(answer);
          socket.write(
            `HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(
              text,
            )}\r\n\r\n${text}`,
          );
        } else if (method === "POST") {
          socket.write("HTTP/1.1 204 No Content\r\n\r\n");
        } else {
          const text = JSON.stringify({ error: { code: "not_found", message: "Not found" } });
          socket.write(
            `HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(
              text,
            )}\r\n\r\n${text}`,
          );
        }
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as net.AddressInfo).port;

  const client = new SocialClient({
    baseUrl: `http://127.0.0.1:${port}`,
    userAgent: "brawl-online-launcher/0.2.44",
    getToken: async () => "token-of-the-session",
    onlineDir: () => dir,
    sleep: async () => undefined,
  });
  const tick = (ms = 15) => new Promise((resolve) => setTimeout(resolve, ms));
  const until = async (pred: () => boolean) => {
    for (let i = 0; i < 400 && !pred(); i++) {
      await tick();
    }
    if (!pred()) {
      throw new Error("timed out");
    }
  };
  const seen = (start: string) => requests.some((r) => r.line.startsWith(start));

  await client.connect(ME);
  await until(() => push !== undefined);
  const member = { uid: BOB, displayName: "bob", connectCode: "BO#7", ...BOB_KEYS };
  const chat = [
    { id: 10, uid: BOB, displayName: "bob", connectCode: "BO#7", text: "ten", at: "2026-12-02T20:00:00Z" },
    { id: 11, uid: BOB, displayName: "bob", connectCode: "BO#7", text: "eleven", at: "2026-12-02T20:00:01Z" },
  ];
  push!(`data: ${JSON.stringify({ type: "welcome", you: ME, online: [member], room: null, chat })}\n\n`);
  await until(() => client.getState().status === "online");
  await until(() => seen("GET /v1/friends") && seen("POST /v1/me/ignores/import") && seen("POST /v1/social/feeds"));
  await tick(50);
  // From here on, one request at a time.
  await client.sendGlobal('héllo \u{1f600} "q" \\ <b>');
  await client.loadOlderGlobal();
  await client.deleteGlobal(12);
  await client.reportGlobal(12);
  await client.reportDm(BOB, [
    { id: "x", own: false, text: "cleaned", at: 1, proof: { seq: "7", sig: "ab".repeat(64), raw: "as‮signed" } },
    { id: "y", own: false, text: "plain ねこ", at: 2, proof: { seq: "9007199254740991", sig: "cd".repeat(64) } },
    { id: "z", own: true, text: "mine", at: 3 },
  ]);
  await client.invite(BOB);
  push!(`data: ${JSON.stringify({ type: "invite", from: BOB, kind: "direct", connectCode: "BO#7" })}\n\n`);
  await until(() => client.getState().invites.length === 1);
  await client.answerInvite(client.getState().invites[0].id, false);
  await client.setIgnored(CAROL, true);
  await until(() => seen("PUT /v1/me/ignores/"));
  await tick(50);
  await client.setIgnored(CAROL, false);
  await until(() => seen("DELETE /v1/me/ignores/"));
  await tick(50);
  const friendReads = () => requests.filter((r) => r.line.startsWith("GET /v1/friends")).length;
  await until(() => friendReads() === 3);
  await client.sendFriendRequest("  DA#2 ");
  await client.acceptFriend(DAVE);
  await client.declineFriend(DAVE);
  // Refused (404): the lists are read again.
  await client.cancelFriendRequest(DAVE);
  await until(() => friendReads() === 4);
  await client.removeFriend(DAVE);
  await until(() => friendReads() === 5);
  await client.ignoredPlayers();
  client.setFeeds({ live: true });
  await until(() => requests.filter((r) => r.line.startsWith("POST /v1/social/feeds")).length === 2);
  await client.sendMessage(BOB, "  hello   bob ");
  client.disconnect();
  await tick(50);
  server.close();
  await rm(dir, { recursive: true, force: true });

  const marked = requests.map((r) => ({
    line: r.line,
    headers: r.headers.map((h) =>
      h
        .replace(`127.0.0.1:${port}`, "127.0.0.1:<port>")
        .replace(/^(x-chat-kx(?:-sig)?: )([0-9a-f]+)$/i, (_, name: string, v: string) => `${name}<hex ${v.length}>`),
    ),
    body: r.body.replace(/"box":"([0-9a-f]+)"/, (_, v: string) => `"box":"<hex ${v.length}>"`),
  }));
  process.stdout.write(`${JSON.stringify({ requests: marked }, null, 1)}\n`);
  process.exit(0);
}

void main();
