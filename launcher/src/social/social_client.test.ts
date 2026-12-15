import { mkdtemp, readFile, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ChatHistory } from "./chat_history";
import {
  boxAd,
  dmGroup,
  encodePlaintext,
  fromHex,
  identityPublic,
  kxPublic,
  open,
  pairKey,
  parsePlaintext,
  randomNonce,
  randomSecret,
  seal,
  sessionGroup,
  signKx,
  signMessage,
  toHex,
  verifyMessage,
} from "./crypto";
import {
  HIDDEN_FILE,
  IDENTITY_FILE,
  loadIdentitySeed,
  readHidden,
  readHiddenFile,
  syncedHiddenFile,
  writeHidden,
} from "./shared_files";
import { SocialClient } from "./social_client";
import type { SocialEvent } from "./types";

const ME = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const BOB = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const CAROL = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const DAVE = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

/** A player on the other end, with real keys. */
function fakePeer(uid: string, name: string, code: string) {
  const seed = randomSecret();
  const kxSecret = randomSecret();
  const kx = kxPublic(kxSecret);
  return {
    uid,
    seed,
    kxSecret,
    seq: 0n,
    member: {
      uid,
      displayName: name,
      connectCode: code,
      idKey: toHex(identityPublic(seed)),
      kx: toHex(kx),
      kxSig: toHex(signKx(seed, sessionGroup(uid), kx)),
    },
  };
}
type FakePeer = ReturnType<typeof fakePeer>;

/** A fake accounts server: the stream is pushed by the test, POSTs are recorded. */
function fakeServer() {
  let push: ((s: string) => void) | undefined;
  let close: (() => void) | undefined;
  const posts: { path: string; body: any }[] = [];
  /** Every request but the stream, in order. */
  const calls: { method: string; path: string; body: any }[] = [];
  /** Answers by `"<METHOD> <path>"`; GET, PUT and DELETE without one are 404. */
  const routes: Record<string, (body: any) => unknown> = {};
  let streamHeaders: Record<string, string> = {};
  let postStatus = 204;
  const fetchFn = (async (url: string, init?: RequestInit) => {
    const u = new URL(url);
    if (u.pathname === "/v1/social/stream") {
      streamHeaders = init?.headers as Record<string, string>;
      const enc = new TextEncoder();
      const body = new ReadableStream<Uint8Array>({
        start(c) {
          push = (s) => c.enqueue(enc.encode(s));
          close = () => c.close();
          init?.signal?.addEventListener("abort", () => {
            try {
              c.error(new Error("aborted"));
            } catch {
              // closed already
            }
          });
        },
      });
      return new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } });
    }
    const method = init?.method ?? "GET";
    const body = init?.body !== undefined ? JSON.parse(String(init.body)) : undefined;
    calls.push({ method, path: u.pathname, body });
    const route = routes[`${method} ${u.pathname}`];
    if (route) {
      // A route may answer with another status: `{ status, body }` under `__reply`.
      const out: any = route(body);
      if (out?.__reply) {
        return new Response(JSON.stringify(out.__reply.body), { status: out.__reply.status });
      }
      return new Response(JSON.stringify(out), { status: 200 });
    }
    if (method !== "POST") {
      return new Response(JSON.stringify({ error: { code: "not_found", message: "Not found" } }), { status: 404 });
    }
    posts.push({ path: u.pathname, body });
    if (postStatus >= 400) {
      return new Response(JSON.stringify({ error: { code: "x", message: "That player is offline." } }), {
        status: postStatus,
      });
    }
    if (u.pathname === "/v1/social/invite") {
      return new Response(JSON.stringify({ kind: "direct" }), { status: 200 });
    }
    return new Response(null, { status: 204 });
  }) as unknown as typeof fetch;
  return {
    fetchFn,
    posts,
    calls,
    routes,
    send: (ev: unknown) => push!(`data: ${JSON.stringify(ev)}\n\n`),
    raw: (s: string) => push!(s),
    close: () => close?.(),
    myKx: () => fromHex(streamHeaders["X-Chat-Kx"], 32)!,
    myIdKey: () => fromHex(streamHeaders["X-Chat-Key"], 32)!,
    setPostStatus: (s: number) => {
      postStatus = s;
    },
  };
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 15));

async function until(pred: () => boolean) {
  for (let i = 0; i < 200 && !pred(); i++) {
    await tick();
  }
  expect(pred()).toBe(true);
}

describe("social client", () => {
  let dir: string;
  let server: ReturnType<typeof fakeServer>;
  let client: SocialClient;
  let events: SocialEvent[];
  let bob: FakePeer;
  let history: ChatHistory;

  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "social-"));
    server = fakeServer();
    history = new ChatHistory(path.join(dir, "chat-history"));
    client = new SocialClient({
      baseUrl: "http://accounts",
      userAgent: "test",
      getToken: async () => "token",
      onlineDir: () => dir,
      history,
      fetch: server.fetchFn,
      sleep: async () => undefined,
    });
    events = [];
    client.onEvent((e) => events.push(e));
    bob = fakePeer(BOB, "bob", "BO#7");
    await client.connect(ME);
    await until(() => client.getState().status === "connecting");
    await tick();
    server.send({ type: "welcome", you: ME, online: [bob.member], room: null });
    await until(() => client.getState().status === "online");
  });

  afterEach(async () => {
    client.disconnect();
    await history.flush();
    await rm(dir, { recursive: true, force: true });
  });

  describe("global chat", () => {
    const line = (id: number, uid: string, name: string, text: string) => ({
      id,
      uid,
      displayName: name,
      connectCode: name === "me" ? "ME#1" : "BO#7",
      main: "fox",
      text,
      at: "2026-12-02T20:00:00Z",
    });
    const texts = () => (client.getState().globalChat?.lines ?? []).map((l) => `${l.text}${l.pending ? "?" : ""}`);

    async function welcome(chat: unknown[], shown = chat.length) {
      server.send({
        type: "welcome",
        you: ME,
        online: [bob.member],
        room: null,
        chat,
        self: { uid: ME, displayName: "me", connectCode: "ME#1", main: "marth" },
      });
      await until(() => client.getState().globalChat?.lines.length === shown);
    }

    it("keeps the welcome's lines, adds new ones and drops deleted ones", async () => {
      await welcome([line(1, BOB, "bob", "first"), { id: 2, text: "no author" }], 1);
      expect(texts()).toEqual(["first"]);
      expect(client.getState().globalChat?.lines[0].author).toMatchObject({ displayName: "bob", main: "fox" });
      server.send({ type: "chat", line: line(3, BOB, "bob", "second") });
      server.send({ type: "chat", line: line(3, BOB, "bob", "second") });
      await until(() => texts().length === 2);
      server.send({ type: "chat-delete", id: 1 });
      await until(() => texts().length === 1);
      expect(texts()).toEqual(["second"]);
    });

    it("shows the player's own line at once, then the server's in its place", async () => {
      await welcome([]);
      server.routes["POST /v1/social/chat"] = () => ({ line: line(9, ME, "me", "hi all") });
      const sent = client.sendGlobal("  hi   all ");
      expect(texts()).toEqual(["hi all?"]);
      expect(client.getState().globalChat?.lines[0].author.main).toBe("marth");
      expect(await sent).toEqual({ ok: true });
      expect(texts()).toEqual(["hi all"]);
      expect(server.calls.at(-1)).toMatchObject({ method: "POST", path: "/v1/social/chat", body: { text: "hi all" } });
      // The event for it comes too: it isn't shown twice.
      server.send({ type: "chat", line: line(9, ME, "me", "hi all") });
      await tick();
      expect(texts()).toEqual(["hi all"]);
    });

    it("lets the stream's copy of the player's own line take the pending one's place", async () => {
      await welcome([]);
      server.routes["POST /v1/social/chat"] = () => {
        server.send({ type: "chat", line: line(4, ME, "me", "quick") });
        return { line: line(4, ME, "me", "quick") };
      };
      await client.sendGlobal("quick");
      await tick();
      expect(texts()).toEqual(["quick"]);
    });

    it("drops a line the filter flags without a word, and one the server refuses with its reason", async () => {
      await welcome([line(1, BOB, "bob", "first")]);
      server.routes["POST /v1/social/chat"] = () => ({
        __reply: { status: 422, body: { error: { code: "filtered", message: "Message not sent." } } },
      });
      expect(await client.sendGlobal("something bad")).toEqual({ ok: true });
      expect(texts()).toEqual(["first"]);
      server.routes["POST /v1/social/chat"] = () => ({
        __reply: {
          status: 429,
          body: { error: { code: "rate_limited", message: "You're sending messages too fast." } },
        },
      });
      expect(await client.sendGlobal("again")).toEqual({ ok: false, message: "You're sending messages too fast." });
      expect(texts()).toEqual(["first"]);
    });

    it("reads older pages before the first line while the server has more", async () => {
      await welcome([line(10, BOB, "bob", "ten")]);
      server.routes["GET /v1/social/chat"] = () => ({
        lines: [line(8, BOB, "bob", "eight"), line(9, BOB, "bob", "nine"), line(10, BOB, "bob", "ten")],
        more: false,
      });
      await client.loadOlderGlobal();
      expect(texts()).toEqual(["eight", "nine", "ten"]);
      expect(client.getState().globalChat?.more).toBe(false);
      const reads = server.calls.filter((c) => c.path === "/v1/social/chat" && c.method === "GET").length;
      await client.loadOlderGlobal();
      expect(server.calls.filter((c) => c.path === "/v1/social/chat" && c.method === "GET").length).toBe(reads);
    });

    it("deletes a line for an admin", async () => {
      await welcome([line(1, BOB, "bob", "first"), line(2, BOB, "bob", "second")]);
      server.routes["DELETE /v1/admin/chat/1"] = () => null;
      expect(await client.deleteGlobal(1)).toEqual({ ok: true });
      expect(texts()).toEqual(["second"]);
    });

    it("reports a line", async () => {
      await welcome([line(1, BOB, "bob", "first")]);
      expect(await client.reportGlobal(1)).toEqual({ ok: true });
      expect(server.posts.at(-1)).toEqual({ path: "/v1/social/chat/1/report", body: {} });
      expect(await client.reportGlobal(0)).toEqual({ ok: false, message: "Invalid message." });
    });
  });

  /** A DM from `peer`, sealed to the client's session key. */
  function dmFrom(peer: FakePeer, text: string, opts: { seq?: bigint; tamper?: boolean } = {}) {
    const group = dmGroup(ME, peer.uid);
    const seq = opts.seq ?? ++peer.seq;
    const bytes = new TextEncoder().encode(text);
    const sig = signMessage(peer.seed, group, peer.uid, seq, bytes);
    const key = pairKey(group, peer.kxSecret, server.myKx())!;
    const sealed = seal(key, randomNonce(), boxAd(group, peer.uid, ME), encodePlaintext(seq, sig, bytes));
    if (opts.tamper) {
      sealed[sealed.length - 1] ^= 1;
    }
    return { type: "dm", from: peer.uid, kx: peer.member.kx, box: toHex(sealed) };
  }

  describe("feeds", () => {
    const feedPosts = () => server.posts.filter((p) => p.path === "/v1/social/feeds").map((p) => p.body);
    const feedEvents = () => events.filter((e) => e.type === "feed") as Extract<SocialEvent, { type: "feed" }>[];
    const room = (code: string) => ({ code, players: 1 });

    it("asks for the room list after the welcome and follows its changes", async () => {
      await until(() => feedPosts().length === 1);
      expect(feedPosts()[0]).toEqual({ rooms: true, live: false });
      expect(client.getState().feeds).toEqual({ rooms: false, live: false });
      server.send({
        type: "rooms",
        full: { online: 2, rooms: [room("BBBB")], friendRooms: [room("FFFF")], updatedAt: "x" },
      });
      await until(() => feedEvents().length === 1);
      expect(client.getState().feeds).toEqual({ rooms: true, live: false });
      expect(feedEvents()[0]).toEqual({
        type: "feed",
        feed: "rooms",
        full: { online: 2, rooms: [room("BBBB")], friendRooms: [room("FFFF")], updatedAt: "x" },
      });
      // Changes reach the renderer FEED_EMIT_MS after the last send, as one patch from the list it has.
      server.send({ type: "rooms", patch: { online: 3, rooms: { insert: [{ at: 1, item: room("CCCC") }] } } });
      server.send({ type: "rooms", patch: { online: 4 } });
      await until(() => feedEvents().length === 2);
      expect(feedEvents()[1]).toEqual({
        type: "feed",
        feed: "rooms",
        patch: { online: 4, rooms: { insert: [{ at: 1, item: room("CCCC") }] } },
      });
      // The server's whole list every minute, unchanged but for its time: nothing goes to the renderer.
      server.send({
        type: "rooms",
        full: { online: 4, rooms: [room("BBBB"), room("CCCC")], friendRooms: [room("FFFF")], updatedAt: "y" },
      });
      await new Promise((resolve) => setTimeout(resolve, 2500));
      expect(feedEvents().length).toBe(2);
      // A renderer that asks for a feed that is on gets its whole list again.
      client.setFeeds({ rooms: true });
      await until(() => feedEvents().length === 3);
      expect(feedEvents()[2]).toEqual({
        type: "feed",
        feed: "rooms",
        full: { online: 4, rooms: [room("BBBB"), room("CCCC")], friendRooms: [room("FFFF")], updatedAt: "y" },
      });
    }, 15_000);

    it("asks for the live games while wanted and drops them when not", async () => {
      await until(() => feedPosts().length === 1);
      client.setFeeds({ live: true });
      await until(() => feedPosts().length === 2);
      expect(feedPosts()[1]).toEqual({ rooms: true, live: true });
      server.send({ type: "live", full: { games: [{ id: "a" }] } });
      await until(() => client.getState().feeds?.live === true);
      expect(feedEvents().at(-1)).toEqual({ type: "feed", feed: "live", full: { games: [{ id: "a" }] } });
      client.setFeeds({ live: false });
      expect(client.getState().feeds?.live).toBe(false);
      await until(() => feedPosts().length === 3);
      expect(feedPosts()[2]).toEqual({ rooms: true, live: false });
      // A patch still on its way when it was turned off is dropped.
      const before = feedEvents().length;
      server.send({ type: "live", patch: { games: { remove: ["a"] } } });
      await tick();
      expect(feedEvents().length).toBe(before);
    });

    it("forgets the feeds when the stream ends and asks again after the next welcome", async () => {
      await until(() => feedPosts().length === 1);
      server.send({ type: "rooms", full: { online: 1, rooms: [] } });
      await until(() => client.getState().feeds?.rooms === true);
      server.close();
      await until(() => client.getState().status === "reconnecting" || client.getState().status === "connecting");
      expect(client.getState().feeds).toBeUndefined();
      // A patch with no list to apply to does nothing.
      expect(() => client.handle({ type: "rooms", patch: { online: 2 } })).not.toThrow();
      await tick();
      server.send({ type: "welcome", you: ME, online: [], room: null });
      await until(() => client.getState().status === "online");
      await until(() => feedPosts().length === 2);
    });
  });

  it("lists players and signs its session key with the identity key it stored", async () => {
    const state = client.getState();
    expect(state.online).toEqual([{ uid: BOB, displayName: "bob", connectCode: "BO#7" }]);
    const seed = fromHex((await readFile(path.join(dir, IDENTITY_FILE), "utf8")).trim(), 32)!;
    expect(toHex(identityPublic(seed))).toBe(toHex(server.myIdKey()));
    const carol = fakePeer(CAROL, "carol", "CA#1");
    server.send({ type: "online", member: carol.member });
    await until(() => client.getState().online.length === 2);
    expect(
      client
        .getState()
        .online.map((p) => p.displayName)
        .sort(),
    ).toEqual(["bob", "carol"]);
    server.send({ type: "offline", uid: BOB });
    await until(() => client.getState().online.length === 1);
    // Garbage is skipped.
    server.send({ type: "online", member: { ...carol.member, uid: "nope" } });
    server.send({ type: "online", member: { ...carol.member, uid: BOB, displayName: "\u200b" } });
    server.raw("data: {not json\n\n");
    server.send({ type: "room", room: { code: "KAQB" } });
    await tick();
    expect(client.getState().online.map((p) => p.uid)).toEqual([CAROL]);
    expect(client.getState().room).toBeNull();
    server.send({
      type: "room",
      room: { code: "KFQB", players: 1, openSlots: 2, mode: "1v1", status: "waiting", joinable: true },
    });
    await until(() => client.getState().room?.code === "KFQB");
  });

  it("keeps a player's flag and main when they are known ones, and drops anything else", async () => {
    const carol = fakePeer(CAROL, "carol", "CA#1");
    server.send({ type: "online", member: { ...carol.member, country: "gb-eng", main: "random" } });
    await until(() => client.getState().online.some((p) => p.uid === CAROL));
    expect(client.getState().online.find((p) => p.uid === CAROL)).toEqual({
      uid: CAROL,
      displayName: "carol",
      connectCode: "CA#1",
      country: "gb-eng",
      main: "random",
    });
    // Listed again (a profile change): an unknown flag and character are left out.
    server.send({ type: "online", member: { ...carol.member, country: "zz", main: "<img>" } });
    await until(() => client.getState().online.find((p) => p.uid === CAROL)?.country === undefined);
    expect(client.getState().online.find((p) => p.uid === CAROL)?.main).toBeUndefined();
  });

  it("lists players in a random order that holds until they leave", async () => {
    const carol = fakePeer(CAROL, "carol", "CA#1");
    const dave = fakePeer(DAVE, "_dave", "DA#2");
    const draws = [0.9, 0.5, 0.2];
    const random = vi.spyOn(Math, "random").mockImplementation(() => draws.shift() ?? 0.99);
    try {
      server.send({ type: "online", member: carol.member });
      await until(() => client.getState().online.length === 2);
      server.send({ type: "online", member: dave.member });
      await until(() => client.getState().online.length === 3);
      // Bob's place was drawn at the welcome; carol 0.9, dave 0.5.
      const names = () =>
        client
          .getState()
          .online.map((p) => p.displayName)
          .filter((n) => n !== "bob");
      expect(names()).toEqual(["_dave", "carol"]);
      // A renamed player keeps their place.
      server.send({ type: "online", member: { ...carol.member, displayName: "_carol" } });
      await until(() => names().includes("_carol"));
      expect(names()).toEqual(["_dave", "_carol"]);
      // One who leaves and comes back draws a new one (0.2).
      server.send({ type: "offline", uid: CAROL });
      await until(() => client.getState().online.length === 2);
      server.send({ type: "online", member: carol.member });
      await until(() => client.getState().online.length === 3);
      expect(names()).toEqual(["carol", "_dave"]);
    } finally {
      random.mockRestore();
    }
  });

  it("opens DMs and refuses replays, tampering and other keys", async () => {
    server.send(dmFrom(bob, "hi \u202ethere"));
    await until(() => (client.getState().conversations[BOB]?.lines.length ?? 0) === 1);
    const conv = client.getState().conversations[BOB];
    expect(conv.lines[0]).toMatchObject({ own: false, text: "hi there" });
    expect(conv.unread).toBe(1);
    expect(events).toEqual([{ type: "message", uid: BOB }]);

    server.send(dmFrom(bob, "again", { seq: 1n }));
    server.send(dmFrom(bob, "bad", { tamper: true }));
    server.send({ ...dmFrom(bob, "wrong key"), kx: "11".repeat(32) });
    const carol = fakePeer(CAROL, "carol", "CA#1");
    server.send(dmFrom(carol, "not listed"));
    server.send(dmFrom(bob, "ok"));
    await until(() => client.getState().conversations[BOB].lines.length === 2);
    expect(client.getState().conversations[BOB].lines.map((l) => l.text)).toEqual(["hi there", "ok"]);
    client.markRead(BOB);
    await tick();
    expect(client.getState().conversations[BOB].unread).toBe(0);
  });

  it("reports a player's DMs with their signatures, also from the history of an earlier launch", async () => {
    server.send(dmFrom(bob, "hi ‮there"));
    server.send(dmFrom(bob, "ok"));
    await until(() => (client.getState().conversations[BOB]?.lines.length ?? 0) === 2);
    expect(await client.sendMessage(BOB, "mine")).toEqual({ ok: true });
    const check = (body: any) => {
      expect(body.from).toBe(BOB);
      expect(body.messages.map((m: any) => m.text)).toEqual(["hi ‮there", "ok"]);
      for (const m of body.messages) {
        const signed = new TextEncoder().encode(m.text);
        expect(
          verifyMessage(identityPublic(bob.seed), dmGroup(ME, BOB), BOB, BigInt(m.seq), signed, fromHex(m.sig)!),
        ).toBe(true);
      }
    };
    expect(await client.reportDm(BOB, client.getState().conversations[BOB].lines)).toEqual({ ok: true });
    check(server.posts.at(-1)!.body);

    // The next launch reads them back from disk with their signatures.
    client.disconnect();
    await client.connect(ME);
    await until(() => client.getState().status === "connecting");
    await tick();
    server.send({ type: "welcome", you: ME, online: [bob.member], room: null });
    await until(() => client.getState().status === "online");
    const page = await client.history(BOB, null);
    expect(page.lines).toHaveLength(3);
    expect(await client.reportDm(BOB, page.lines)).toEqual({ ok: true });
    expect(server.posts.at(-1)!.path).toBe("/v1/social/dm/report");
    check(server.posts.at(-1)!.body);

    // A line without a signature (saved before they were kept) is left out; the report still goes.
    const old = { id: "x", own: false, text: "old", at: 1 };
    expect(await client.reportDm(BOB, [old])).toEqual({ ok: true });
    expect(server.posts.at(-1)!.body).toEqual({ from: BOB, messages: [] });
    expect(await client.reportDm(ME, [old])).toEqual({ ok: false, message: "Invalid message." });
  });

  it("sends DMs the other player can open and verify", async () => {
    expect(await client.sendMessage(BOB, "  hello  bob ")).toEqual({ ok: true });
    const post = server.posts.find((p) => p.path === "/v1/social/dm")!;
    expect(post.body.to).toBe(BOB);
    const group = dmGroup(ME, BOB);
    const key = pairKey(group, bob.kxSecret, server.myKx())!;
    const plain = parsePlaintext(open(key, boxAd(group, ME, BOB), fromHex(post.body.box)!)!)!;
    expect(new TextDecoder().decode(plain.text)).toBe("hello bob");
    expect(plain.seq).toBe(1n);
    expect(verifyMessage(server.myIdKey(), group, ME, 1n, plain.text, plain.sig)).toBe(true);
    await until(() => client.getState().conversations[BOB]?.lines.length === 1);
    expect(client.getState().conversations[BOB].lines[0]).toMatchObject({ own: true, text: "hello bob" });

    expect(await client.sendMessage(CAROL, "hi")).toEqual({ ok: false, message: "That player is offline." });
    expect(await client.sendMessage(BOB, "\u200b ")).toEqual({ ok: false, message: "Nothing to send." });
    server.setPostStatus(404);
    expect(await client.sendMessage(BOB, "gone")).toEqual({ ok: false, message: "That player is offline." });
    expect(client.getState().conversations[BOB].lines).toHaveLength(1);
  });

  it("keeps the conversations on disk and pages back the lines this session doesn't have", async () => {
    server.send(dmFrom(bob, "first"));
    await until(() => client.getState().conversations[BOB]?.lines.length === 1);
    expect(await client.sendMessage(BOB, "second")).toEqual({ ok: true });
    // Both are in the conversation, so the history has nothing more for the window.
    expect(await client.history(BOB, null)).toEqual({ lines: [], before: null });

    // The next launch: the conversation starts empty and the history has it.
    client.disconnect();
    await client.connect(ME);
    await until(() => client.getState().status === "connecting");
    await tick();
    server.send({ type: "welcome", you: ME, online: [bob.member], room: null });
    await until(() => client.getState().status === "online");
    expect(client.getState().conversations[BOB]).toBeUndefined();
    const page = await client.history(BOB, null);
    expect(page.lines.map((l) => [l.own, l.text])).toEqual([
      [false, "first"],
      [true, "second"],
    ]);
    expect(page.before).toBeNull();
    // A new line this session is the window's already.
    server.send(dmFrom(bob, "third"));
    await until(() => client.getState().conversations[BOB]?.lines.length === 1);
    expect((await client.history(BOB, null)).lines.map((l) => l.text)).toEqual(["first", "second"]);
    // Nobody else's, and not without an account.
    expect(await client.history("nope", null)).toEqual({ lines: [], before: null });
    client.disconnect();
    expect(await client.history(BOB, null)).toEqual({ lines: [], before: null });
  });

  it("lists the conversations for the messages list, naming players who are offline", async () => {
    server.send(dmFrom(bob, "hi"));
    await until(() => client.getState().conversations[BOB]?.lines.length === 1);
    expect(await client.sendMessage(BOB, "hey")).toEqual({ ok: true });
    // An older conversation on disk with nobody's name (from before player.json): its profile names it.
    history.append(ME, CAROL, { id: "c1", own: false, text: "old one", at: 5 });
    await history.flush();
    server.routes[`GET /v1/profiles/${CAROL}`] = () => ({
      uid: CAROL,
      displayName: "carol",
      connectCode: "CA#1",
      mains: ["fox"],
      showMain: true,
      country: "se",
      showCountry: false,
    });
    const list = await client.conversations();
    expect(list.map((c) => [c.player.uid, c.player.displayName, c.last.text])).toEqual([
      [BOB, "bob", "hey"],
      [CAROL, "carol", "old one"],
    ]);
    expect(list[1].player).toEqual({ uid: CAROL, displayName: "carol", connectCode: "CA#1", main: "fox" });
    // Saved, so the next launch doesn't ask again; bob offline is named from his conversation.
    await history.flush();
    client.disconnect();
    await client.connect(ME);
    await until(() => client.getState().status === "connecting");
    await tick();
    server.send({ type: "welcome", you: ME, online: [], room: null });
    await until(() => client.getState().status === "online");
    const profileCalls = server.calls.filter((c) => c.path.startsWith("/v1/profiles/")).length;
    const again = await client.conversations();
    expect(again.map((c) => [c.player.displayName, c.player.connectCode])).toEqual([
      ["bob", "BO#7"],
      ["carol", "CA#1"],
    ]);
    expect(server.calls.filter((c) => c.path.startsWith("/v1/profiles/")).length).toBe(profileCalls);
    client.disconnect();
    expect(await client.conversations()).toEqual([]);
  });

  it("ignores: lines stay, no unread, no sound, no invites; shared with the game's file", async () => {
    await client.setIgnored(BOB, true);
    expect(JSON.parse(await readFile(path.join(dir, HIDDEN_FILE), "utf8"))).toEqual({ hidden: [BOB] });
    await until(() => client.getState().ignored.includes(BOB));
    server.send(dmFrom(bob, "psst"));
    server.send({ type: "invite", from: BOB, kind: "direct", connectCode: "BO#7" });
    await until(() => client.getState().conversations[BOB]?.lines.length === 1);
    expect(client.getState().conversations[BOB].unread).toBe(0);
    expect(client.getState().invites).toEqual([]);
    expect(events).toEqual([]);

    // The game unignores bob in its own file; the launcher picks it up.
    await new Promise((resolve) => setTimeout(resolve, 20));
    await writeFile(path.join(dir, HIDDEN_FILE), JSON.stringify({ hidden: [] }));
    await until(() => client.getState().ignored.length === 0);
  }, 10_000);

  it("takes valid invites and answers them", async () => {
    server.send({ type: "invite", from: BOB, kind: "direct", connectCode: "XX#1" });
    server.send({ type: "invite", from: CAROL, kind: "direct", connectCode: "CA#1" });
    server.send({ type: "invite", from: BOB, kind: "room", room: { code: "KFQB" } });
    server.send({
      type: "invite",
      from: BOB,
      kind: "room",
      room: { code: "KFQB", players: 1, openSlots: 4, mode: "ffa", status: "waiting", joinable: true },
    });
    await until(() => client.getState().invites.length === 1);
    const inv = client.getState().invites[0];
    expect(inv).toMatchObject({ kind: "room", from: { uid: BOB }, room: { code: "KFQB", mode: "ffa" } });
    expect(events.map((e) => e.type)).toEqual(["invite"]);
    server.send({ type: "invite", from: BOB, kind: "direct", connectCode: "BO#7" });
    await until(() => client.getState().invites[0]?.kind === "direct");
    expect(client.getState().invites).toHaveLength(1);
    expect(await client.answerInvite(client.getState().invites[0].id, true)).toEqual({ ok: true });
    expect(server.posts.at(-1)).toEqual({ path: "/v1/social/invite/answer", body: { from: BOB, accept: true } });
    await until(() => client.getState().invites.length === 0);

    server.send({ type: "invite-answer", by: BOB, kind: "direct", accept: true, connectCode: "BO#7" });
    await until(() => events.length === 3);
    expect(events[2]).toEqual({
      type: "invite-answer",
      player: { uid: BOB, displayName: "bob", connectCode: "BO#7" },
      kind: "direct",
      accept: true,
    });
    expect(await client.invite(BOB)).toEqual({ ok: true, kind: "direct" });
  });

  it("keeps the player's Other Games room and takes invites to one (bug report #470)", async () => {
    const pxph = { code: "PXPH", game: "REX Raturdays TE", players: 1, open: 2, joinable: true };
    expect(client.getState().modsRoom).toBeNull();
    server.send({ type: "mods-room", room: pxph });
    await until(() => client.getState().modsRoom != null);
    expect(client.getState().modsRoom).toEqual(pxph);
    // One that isn't a room changes nothing; null is none.
    server.send({ type: "mods-room", room: { ...pxph, code: "AAAA" } });
    server.send({ type: "mods-room", room: { ...pxph, players: 2, joinable: false } });
    await until(() => client.getState().modsRoom?.joinable === false);
    expect(client.getState().modsRoom?.code).toBe("PXPH");
    server.send({ type: "mods-room", room: null });
    await until(() => client.getState().modsRoom === null);

    server.send({ type: "invite", from: BOB, kind: "mods", room: { ...pxph, game: "" } });
    server.send({ type: "invite", from: BOB, kind: "mods", room: { ...pxph, game: "REX\u0007 Raturdays TE" } });
    await until(() => client.getState().invites.length === 1);
    expect(client.getState().invites[0]).toMatchObject({ kind: "mods", from: { uid: BOB }, modsRoom: pxph });
    expect(client.getState().invites[0].room).toBeUndefined();

    server.send({ type: "invite-answer", by: BOB, kind: "mods", accept: true, connectCode: "BO#7" });
    await until(() => events.some((e) => e.type === "invite-answer"));
    expect(events.find((e) => e.type === "invite-answer")).toMatchObject({ kind: "mods", accept: true });
    server.routes["POST /v1/social/invite"] = () => ({ kind: "mods" });
    expect(await client.invite(BOB)).toEqual({ ok: true, kind: "mods" });
  });

  it("stops when another launcher takes over, reconnects after a drop", async () => {
    server.close();
    await until(() => client.getState().status === "connecting" || client.getState().status === "reconnecting");
    await tick();
    server.send({ type: "welcome", you: ME, online: [], room: null });
    await until(() => client.getState().status === "online");
    server.send({ type: "replaced" });
    await until(() => client.getState().status === "off");
    expect(client.getState().message).toMatch(/another launcher/);
    expect(events.at(-1)).toEqual({ type: "replaced" });
  });

  it("keeps the player's own search and match for the queue box, null once disconnected", async () => {
    expect(client.getState().queue).toBeNull();
    const since = "2026-11-14T21:00:00.000Z";
    server.send({ type: "queue", queue: { state: "searching", mode: "twos", since, partner: bob.member } });
    await until(() => client.getState().queue?.state === "searching");
    expect(client.getState().queue).toEqual({
      state: "searching",
      mode: "twos",
      since,
      partner: { uid: BOB, displayName: "bob", connectCode: "BO#7" },
    });
    server.send({
      type: "queue",
      queue: {
        state: "playing",
        mode: "ranked",
        opponents: [{ uid: CAROL, displayName: "carol", connectCode: "CA#1", main: "fox" }, { uid: "nope" }],
        game: 2,
        wins: [1, 0],
        liveId: "0123456789ab",
      },
    });
    await until(() => client.getState().queue?.state === "playing");
    expect(client.getState().queue).toEqual({
      state: "playing",
      mode: "ranked",
      opponents: [{ uid: CAROL, displayName: "carol", connectCode: "CA#1", main: "fox" }],
      game: 2,
      wins: [1, 0],
      liveId: "0123456789ab",
    });
    // Nonsense changes nothing: an unknown mode, a bad score, a bad time.
    server.send({ type: "queue", queue: { state: "searching", mode: "rooms", since } });
    server.send({ type: "queue", queue: { state: "playing", mode: "ranked", opponents: [], game: 1, wins: [1] } });
    server.send({ type: "queue", queue: { state: "searching", mode: "ranked", since: "soon" } });
    await tick();
    expect(client.getState().queue?.state).toBe("playing");
    server.send({ type: "queue", queue: null });
    await until(() => client.getState().queue === null);

    // A welcome brings the search back; a dropped stream forgets it until the next welcome.
    server.send({ type: "queue", queue: { state: "searching", mode: "unranked", since } });
    await until(() => client.getState().queue?.state === "searching");
    server.close();
    await until(() => client.getState().status !== "online");
    expect(client.getState().queue).toBeNull();
    await tick();
    server.send({
      type: "welcome",
      you: ME,
      online: [],
      room: null,
      queue: { state: "searching", mode: "unranked", since },
    });
    await until(() => client.getState().status === "online");
    expect(client.getState().queue).toEqual({ state: "searching", mode: "unranked", since });
    client.disconnect();
    expect(client.getState().queue).toBeNull();
  });

  it("passes a launcher search's match and its end on (every-game.md §6)", async () => {
    const opponent = { uid: BOB, displayName: "bob", connectCode: "BO#7" };
    // Nonsense first: no game, an unknown mode, no opponent.
    server.send({ type: "search-found", mode: "unranked", game: "", opponent });
    server.send({ type: "search-found", mode: "twos", game: "rex-0.5", opponent });
    server.send({ type: "search-found", mode: "ranked", game: "rex-0.5" });
    server.send({
      type: "search-found",
      pair: 3,
      mode: "ranked",
      game: "rex-0.5",
      opponent: { ...opponent, extra: 1 },
    });
    await until(() => events.some((e) => e.type === "search-found"));
    expect(events.filter((e) => e.type === "search-found")).toEqual([
      { type: "search-found", pair: 3, mode: "ranked", game: "rex-0.5", opponent },
    ]);
    server.send({ type: "search-ended" });
    await until(() => events.some((e) => e.type === "search-ended"));
  });

  it("passes an account change on, and stops for good on a ban", async () => {
    server.send({ type: "account" });
    await until(() => events.some((e) => e.type === "account"));
    expect(client.getState().status).toBe("online");
    server.send({ type: "banned" });
    await until(() => client.getState().status === "off");
    expect(client.getState().message).toBe("This account is banned.");
    expect(events.at(-1)).toEqual({ type: "banned" });
  });
});

describe("shared chat files", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "chatfiles-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  it("makes the identity key once and reads the game's", async () => {
    const a = await loadIdentitySeed(dir);
    expect(toHex(await loadIdentitySeed(dir))).toBe(toHex(a));
    expect(await readFile(path.join(dir, IDENTITY_FILE), "utf8")).toBe(`${toHex(a)}\n`);
    await writeFile(path.join(dir, IDENTITY_FILE), `${"AB".repeat(32)}\r\n`);
    expect(toHex(await loadIdentitySeed(dir))).toBe("ab".repeat(32));
    await writeFile(path.join(dir, IDENTITY_FILE), "garbage");
    const fresh = await loadIdentitySeed(dir);
    expect(fresh).toHaveLength(32);
    expect(await readFile(path.join(dir, `${IDENTITY_FILE}.bad`), "utf8")).toBe("garbage");
  });

  it("reads and writes the ignore list", async () => {
    expect(await readHidden(dir)).toEqual([]);
    await writeHidden(dir, [CAROL, BOB, "junk", BOB]);
    expect(await readHidden(dir)).toEqual([BOB, CAROL]);
    await writeFile(path.join(dir, HIDDEN_FILE), JSON.stringify({ hidden: [BOB, 5, "x"] }));
    expect(await readHidden(dir)).toEqual([BOB]);
    await writeFile(path.join(dir, HIDDEN_FILE), "{");
    expect(await readHidden(dir)).toEqual([]);
  });
});

describe("social client: friends and the account's ignore list", () => {
  let dir: string;
  let server: ReturnType<typeof fakeServer>;
  let client: SocialClient;
  let events: SocialEvent[];

  const carol = { uid: CAROL, displayName: "carol", connectCode: "CA#1", since: "2026-11-14T00:00:00Z" };
  const dave = { uid: DAVE, displayName: "dave", connectCode: "DA#2", main: "fox", since: "2026-11-14T00:00:00Z" };

  /** Connects with the server's answers in place before the welcome. */
  async function start(routes: Record<string, (body: any) => unknown>, file?: string[], synced?: string[]) {
    dir = await mkdtemp(path.join(os.tmpdir(), "social-friends-"));
    if (file) {
      await writeHidden(dir, file);
    }
    if (synced) {
      await writeHidden(dir, synced, syncedHiddenFile(ME));
    }
    server = fakeServer();
    Object.assign(server.routes, routes);
    client = new SocialClient({
      baseUrl: "http://accounts",
      userAgent: "test",
      getToken: async () => "token",
      onlineDir: () => dir,
      fetch: server.fetchFn,
      sleep: async () => undefined,
    });
    events = [];
    client.onEvent((e) => events.push(e));
    await client.connect(ME);
    await until(() => client.getState().status === "connecting");
    await tick();
    server.send({ type: "welcome", you: ME, online: [], room: null });
    await until(() => client.getState().status === "online");
  }

  afterEach(async () => {
    client.disconnect();
    await rm(dir, { recursive: true, force: true });
  });

  const lists = (over: Partial<Record<"friends" | "incoming" | "outgoing", unknown[]>> = {}) => ({
    friends: [],
    incoming: [],
    outgoing: [],
    ...over,
  });

  /** Waits for a file read to hold. */
  async function untilAsync(pred: () => Promise<boolean>) {
    for (let i = 0; i < 300 && !(await pred()); i++) {
      await tick();
    }
    expect(await pred()).toBe(true);
  }

  it("reads the lists after the welcome, checks them, and pops up a request that arrives", async () => {
    let answer = lists({
      friends: [carol, { ...carol, uid: "nope" }, { ...dave, connectCode: "" }],
      outgoing: [dave],
    });
    await start({ "GET /v1/friends": () => answer });
    await until(() => client.getState().friends.loaded);
    expect(client.getState().friends.friends.map((f) => f.uid)).toEqual([CAROL]);
    expect(client.getState().friends.outgoing[0]).toEqual({ ...dave });

    answer = lists({ friends: [carol], incoming: [dave] });
    server.send({ type: "friends", change: "request", player: dave });
    await until(() => client.getState().requestPopups.length === 1);
    expect(events).toContainEqual({ type: "friend-request", player: dave });
    await until(() => client.getState().friends.incoming.length === 1);
    // Closing the pop-up keeps the request.
    client.dismissRequestPopup(DAVE);
    expect(client.getState().requestPopups).toEqual([]);
    expect(client.getState().friends.incoming.map((f) => f.uid)).toEqual([DAVE]);

    // Accepting answers with the new lists.
    server.routes[`POST /v1/friends/requests/${DAVE}/accept`] = () => lists({ friends: [carol, dave] });
    expect(await client.acceptFriend(DAVE)).toEqual({ ok: true });
    expect(client.getState().friends.friends.map((f) => f.uid)).toEqual([CAROL, DAVE]);
    // The player's own request accepted is an event (a toast).
    server.send({ type: "friends", change: "accepted", player: carol });
    await until(() => events.some((e) => e.type === "friend-accepted"));
  });

  it("sends a request by code and says whether they are friends now", async () => {
    await start({
      "GET /v1/friends": () => lists(),
      "POST /v1/friends/requests": (body) => ({
        status: body.to === "CA#1" ? "friends" : "sent",
        player: body.to === "CA#1" ? carol : dave,
        ...lists({ outgoing: [dave] }),
      }),
    });
    expect(await client.sendFriendRequest("  DA#2 ")).toEqual({ ok: true, status: "sent", player: dave });
    expect(server.calls.find((c) => c.path === "/v1/friends/requests")?.body).toEqual({ to: "DA#2" });
    expect(client.getState().friends.outgoing.map((f) => f.uid)).toEqual([DAVE]);
    expect(await client.sendFriendRequest("CA#1")).toMatchObject({ ok: true, status: "friends" });
    expect(await client.sendFriendRequest("  ")).toMatchObject({ ok: false });
  });

  it("uploads the install's ignore list once, then keeps the account's in the game's file", async () => {
    let account: string[] = [];
    await start(
      {
        "GET /v1/friends": () => lists(),
        "GET /v1/me/ignores": () => ({ ignored: account, imported: false }),
        "POST /v1/me/ignores/import": (body) => {
          account = body.uids;
          return { ignored: account, imported: true };
        },
        [`PUT /v1/me/ignores/${CAROL}`]: () => {
          account = [...account, CAROL];
          return { ignored: account, imported: true };
        },
      },
      [BOB],
    );
    await until(() => server.calls.some((c) => c.path === "/v1/me/ignores/import"));
    expect(server.calls.find((c) => c.path === "/v1/me/ignores/import")?.body).toEqual({ uids: [BOB] });
    await untilAsync(async () => (await readHiddenFile(dir, syncedHiddenFile(ME))) !== null);
    expect(await readHiddenFile(dir, syncedHiddenFile(ME))).toEqual([BOB]);

    // The game ignores carol: the account follows (the file is looked at every 2 s).
    await writeHidden(dir, [BOB, CAROL]);
    await untilAsync(async () => server.calls.some((c) => c.method === "PUT" && c.path === `/v1/me/ignores/${CAROL}`));
    // The account's answer lands in the install's copy, the client's last file write (the state has
    // carol as soon as the file is seen, before the PUT: waiting for it let teardown race the write).
    await untilAsync(async () => (await readHiddenFile(dir, syncedHiddenFile(ME)))?.includes(CAROL) === true);
    expect(client.getState().ignored).toContain(CAROL);
  });

  it("names the ignored players for Settings, the account's list first", async () => {
    await start(
      {
        "GET /v1/friends": () => lists(),
        "GET /v1/me/ignores": () => ({
          ignored: [CAROL, DAVE],
          imported: true,
          players: [dave, carol, { ...carol, uid: "nope" }, { uid: BOB, displayName: "not ignored" }],
        }),
      },
      [CAROL, DAVE],
      [CAROL, DAVE],
    );
    await until(() => client.getState().ignored.length === 2);
    const players = await client.ignoredPlayers();
    expect(players.map((p) => [p.uid, p.displayName])).toEqual([
      [DAVE, "dave"],
      [CAROL, "carol"],
    ]);
    expect(players[0].main).toBe("fox");
  });

  it("with the install's copy, sends only what the game changed since", async () => {
    // The account has bob and dave; this install's game unignored bob and ignored carol while the
    // launcher was closed.
    await start(
      {
        "GET /v1/friends": () => lists(),
        "GET /v1/me/ignores": () => ({ ignored: [BOB, DAVE], imported: true }),
        [`PUT /v1/me/ignores/${CAROL}`]: () => ({ ignored: [BOB, DAVE, CAROL], imported: true }),
        [`DELETE /v1/me/ignores/${BOB}`]: () => ({ ignored: [DAVE, CAROL], imported: true }),
      },
      [CAROL],
      [BOB],
    );
    await until(() => client.getState().ignored.length === 2);
    const changes = server.calls
      .filter((c) => c.method === "PUT" || c.method === "DELETE")
      .map((c) => `${c.method} ${c.path}`);
    expect(changes).toEqual([`PUT /v1/me/ignores/${CAROL}`, `DELETE /v1/me/ignores/${BOB}`]);
    expect([...client.getState().ignored].sort()).toEqual([CAROL, DAVE].sort());
    expect([...(await readHidden(dir))].sort()).toEqual([CAROL, DAVE].sort());
  });

  it("without a copy (another computer), only adds what this file has", async () => {
    await start(
      {
        "GET /v1/friends": () => lists(),
        "GET /v1/me/ignores": () => ({ ignored: [DAVE], imported: true }),
        [`PUT /v1/me/ignores/${CAROL}`]: () => ({ ignored: [DAVE, CAROL], imported: true }),
      },
      [CAROL],
    );
    await until(() => client.getState().ignored.length === 2);
    expect(server.calls.filter((c) => c.method === "DELETE")).toEqual([]);
    expect([...(await readHidden(dir))].sort()).toEqual([CAROL, DAVE].sort());
  });
});
