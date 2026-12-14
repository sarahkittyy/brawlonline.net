/**
 * What auth.ts and peer_ping.ts do: authorizeUrl and readCallback over many inputs; the sign-in
 * listener's answers byte for byte (its Date masked) to raw requests, and whether it closes the
 * connection after them; summarize over made-up and random samples; runPeerPing against a stand-in
 * rendezvous and peer on 127.0.0.1 (the packets it sends, what it answers, what it reports).
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/auth.golden.ts > src-tauri/crates/brawlback/tests/golden/auth.json
 */
import dgram from "dgram";
import net from "net";

import { authorizeUrl, readCallback, SignInListener } from "../../../../../src/dolphin/brawlback/auth";
import { runPeerPing, splitHostPort, summarize } from "../../../../../src/dolphin/brawlback/peer_ping";

net.setDefaultAutoSelectFamily(false);

const authorize = [
  { mode: "sign-in" as const, redirectUri: "http://127.0.0.1:1/auth/callback", state: "s", challenge: "c" },
  {
    mode: "sign-up" as const,
    redirectUri: "http://127.0.0.1:65535/auth/callback",
    state: "a-b_c",
    challenge: "x".repeat(43),
  },
  {
    mode: "sign-in" as const,
    redirectUri: "http://h/a b?c=d&e=f#g",
    state: "~!*'()+= &é😀",
    challenge: "/?%",
    clientId: "client_X Y",
  },
  { mode: "sign-in" as const, redirectUri: "", state: "", challenge: "", clientId: "" },
];

const callbacks = [
  "/auth/callback?state=s&code=abc",
  "/auth/callback?state=other&code=abc",
  "/auth/callback?state=s&error=access_denied&error_description=No",
  "/auth/callback?state=s&error=access_denied&error_description=",
  "/auth/callback?state=s&error=&code=c",
  "/auth/callback?state=s&error=access_denied",
  "/auth/callback?state=s",
  "/auth/callback?state=s&code=",
  "/auth/callback?code=a&state=s&code=b",
  "/auth/callback?state=s&state=t&code=a",
  "/auth/callback?state=%73&code=a%20b+c",
  "/auth/callback?state=s&code=%E2%82%AC%ZZ",
  "/auth/callback?state=s&code=%FF",
  "/auth/callback/?state=s&code=a",
  "/AUTH/callback?state=s&code=a",
  "/auth/./callback?state=s&code=a",
  "/auth/x/../callback?state=s&code=a",
  "/auth/%63allback?state=s&code=a",
  "//evil/auth/callback?state=s&code=a",
  "http://other:9/auth/callback?state=s&code=a",
  "/auth/callback#state=s&code=a",
  "/auth/callback?state=s&code=a#frag",
  "auth/callback?state=s&code=a",
  "/favicon.ico",
  "/",
  "",
  "*",
  "http://[bad/auth/callback?state=s",
  "/auth/callback?state=s;code=a",
  "/auth/callback?state=s&&code=a&",
  "/auth/callback?=x&state=s&code=y",
];

/** Sends raw bytes on a fresh connection; what comes back within a while, and whether it was closed. */
function exchange(port: number, request: string): Promise<{ response: string; closed: boolean }> {
  return new Promise((resolve) => {
    const socket = net.connect(port, "127.0.0.1");
    const chunks: Buffer[] = [];
    let closed = false;
    let timer: NodeJS.Timeout | undefined;
    const finish = () => {
      clearTimeout(timer);
      socket.destroy();
      const response = Buffer.concat(chunks)
        .toString("latin1")
        .replace(/Date: [^\r]*\r\n/g, "Date: <date>\r\n");
      resolve({ response, closed });
    };
    const wait = () => {
      clearTimeout(timer);
      timer = setTimeout(finish, 400);
    };
    socket.on("data", (data) => {
      chunks.push(data);
      wait();
    });
    socket.on("end", () => {
      closed = true;
      finish();
    });
    socket.on("close", () => {
      closed = true;
      finish();
    });
    socket.on("error", () => undefined);
    socket.on("connect", () => {
      socket.write(Buffer.from(request, "latin1"));
      wait();
    });
  });
}

const rawRequests = [
  "GET /reachable HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
  "GET /reachable HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /favicon.ico HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
  "GET /favicon.ico HTTP/1.1\r\nHost: x\r\nConnection: Keep-Alive, Close\r\n\r\n",
  "GET /favicon.ico HTTP/1.0\r\n\r\n",
  "GET /favicon.ico HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
  "GET /go HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /page HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /page?ok=0 HTTP/1.1\r\nHost: x\r\n\r\n",
  "HEAD /page HTTP/1.1\r\nHost: x\r\n\r\n",
  "POST /page HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello",
  "GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\nGET /page HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /page HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\nGET /page HTTP/1.1\r\nHost: x\r\n\r\n",
  "\r\nGET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /favicon.ico HTTP/1.1\r\n\r\n",
  "GET http://127.0.0.1/page HTTP/1.1\r\nHost: x\r\n\r\n",
  "garbage\r\n\r\n",
  "GET /favicon.ico HTTP/2.0\r\nHost: x\r\n\r\n",
  "GET  /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n",
  "get /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /favicon.ico HTTP/1.1\r\nHost x\r\n\r\n",
  "GET /a b HTTP/1.1\r\nHost: x\r\n\r\n",
];

async function listenerAnswers() {
  const listener = new SignInListener();
  const port = await listener.open();
  listener.attach((url) => {
    if (url === "/go") {
      return { redirect: "https://example.com/a?b=c&d=%20" };
    }
    if (url === "/page" || url === "http://127.0.0.1/page") {
      return { page: "Fertig — ü 😀" };
    }
    if (url.startsWith("/page?")) {
      return { page: "" };
    }
    return null;
  });
  const out = [];
  for (const request of rawRequests) {
    out.push({ request, ...(await exchange(port, request)) });
  }
  listener.close();
  return out;
}

/** A small random generator from a fixed seed (mulberry32). */
function random(seed: number) {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function summaries() {
  const next = random(7);
  const cases: { samples: [string, { nonce: number; micros: number }[]][]; sent: number }[] = [
    {
      samples: [
        [
          "peer",
          [
            { nonce: 1, micros: 30_400 },
            { nonce: 2, micros: 34_600 },
            { nonce: 4, micros: 31_000 },
          ],
        ],
      ],
      sent: 10,
    },
    { samples: [], sent: 10 },
    { samples: [["a", []]], sent: 10 },
    { samples: [["a", [{ nonce: 1, micros: 499 }]]], sent: 0 },
    { samples: [["a", [{ nonce: 1, micros: 500 }]]], sent: 1 },
    { samples: [["a", [{ nonce: 1, micros: 1500 }]]], sent: 3 },
    { samples: [["a", [{ nonce: 1, micros: 2500 }]]], sent: 2 },
    {
      samples: [
        ["a", [{ nonce: 3, micros: 9000 }]],
        ["b", [{ nonce: 1, micros: 100 }]],
      ],
      sent: 5,
    },
  ];
  for (let i = 0; i < 40; i++) {
    const peers = 1 + Math.floor(next() * 3);
    const sent = Math.floor(next() * 12);
    const samples: [string, { nonce: number; micros: number }[]][] = [];
    for (let p = 0; p < peers; p++) {
      const list = [];
      const count = 1 + Math.floor(next() * 10);
      for (let n = 0; n < count; n++) {
        list.push({ nonce: 1 + Math.floor(next() * 10), micros: Math.floor(next() * 200_000) });
      }
      samples.push([`p${p}`, list]);
    }
    cases.push({ samples, sent });
  }
  return cases.map(({ samples, sent }) => ({ samples, sent, summary: summarize(new Map(samples), sent) }));
}

const hostPorts = [
  "127.0.0.1:5000",
  "[::1]:5000",
  "[::1]:0",
  "host:65535",
  "host:65536",
  "host:0",
  "host:00080",
  "host:",
  ":80",
  "a:b:80",
  "[a]b]:80",
  "[]:80",
  "[x]:80",
  "host:80 ",
  "host:٣",
  "host:99999999999999999999",
  "",
];

function udpSocket(): Promise<dgram.Socket> {
  return new Promise((resolve) => {
    const socket = dgram.createSocket("udp4");
    socket.bind(0, "127.0.0.1", () => resolve(socket));
  });
}

const mask = (value: unknown, port: number) =>
  JSON.parse(JSON.stringify(value).split(`:${port}`).join(":<port>")) as unknown;

/** One runPeerPing against a stand-in rendezvous and peers. */
async function pingScenario(name: string) {
  const rendezvous = await udpSocket();
  const peer = await udpSocket();
  const silent = await udpSocket();
  const rPort = rendezvous.address().port;
  const pPort = peer.address().port;
  const request = {
    probeId: "probe-1",
    playerId: "me",
    token: 'tok"\u0001é',
    secret: "sec",
    rendezvousAddr: `127.0.0.1:${rPort}`,
  };
  const registers: unknown[] = [];
  const pings: unknown[] = [];
  const answers: unknown[] = [];
  let clientPort = 0;
  const players: unknown[] =
    name === "peers"
      ? [
          { player_id: "me", endpoint: `127.0.0.1:${pPort}` },
          { player_id: "x", endpoint: `localhost:${pPort}` },
          { player_id: "x", endpoint: 5 },
          "nope",
          { player_id: "o", endpoint: `127.0.0.1:${pPort}` },
          { player_id: "p", endpoint: `127.0.0.1:${pPort}` },
          { player_id: "q", endpoint: `127.0.0.1:${silent.address().port}` },
          { player_id: "r", endpoint: `127.0.0.1:1` },
        ]
      : [
          { player_id: "me", endpoint: "127.0.0.1:1" },
          { player_id: "other", endpoint: `127.0.0.1:${pPort}` },
        ];
  rendezvous.on("message", (data, source) => {
    clientPort = source.port;
    registers.push(JSON.parse(data.toString()));
    if (name === "manifest timeout") {
      return;
    }
    const send = (value: unknown) => rendezvous.send(JSON.stringify(value), source.port, source.address);
    // Some that are not the manifest first.
    send({ type: "manifest", match_id: "other", players });
    send({ type: "nothing" });
    rendezvous.send("not json", source.port, source.address);
    send({ type: "manifest", match_id: "probe-1", players });
  });
  let greeted = false;
  peer.on("message", (data, source) => {
    const packet = JSON.parse(data.toString()) as { type: string; nonce: number };
    if (packet.type === "pong") {
      answers.push(packet);
      return;
    }
    pings.push(packet);
    if (!greeted) {
      greeted = true;
      const send = (value: unknown) => peer.send(JSON.stringify(value), source.port, source.address);
      send({ type: "ping", probe_id: "probe-1", secret: "sec", nonce: 5 });
      send({ type: "ping", probe_id: "probe-1", secret: "nope", nonce: 6 });
      send({ type: "ping", probe_id: "probe-1", secret: "sec", nonce: 1.5 });
      send({ type: "ping", probe_id: "probe-1", secret: "sec", nonce: "7" });
      send({ type: "ping", probe_id: "probe-2", secret: "sec", nonce: 8 });
      send({ type: "ping", probe_id: "probe-1", secret: "sec", nonce: -0 });
      send({ type: "ping", probe_id: "probe-1", secret: "sec", nonce: 1e21 });
      send({ type: "pong", probe_id: "probe-1", secret: "sec", nonce: 99 });
    }
    if (name === "no samples" || packet.nonce === 3 || packet.nonce === 7) {
      return;
    }
    peer.send(
      JSON.stringify({ type: "pong", probe_id: "probe-1", secret: "sec", nonce: packet.nonce }),
      source.port,
      source.address,
    );
  });
  const abort = new AbortController();
  if (name === "cancelled while registering") {
    rendezvous.removeAllListeners("message");
    rendezvous.on("message", (data, source) => {
      clientPort = source.port;
      registers.push(JSON.parse(data.toString()));
    });
    setTimeout(() => abort.abort(), 500);
  }
  if (name === "cancelled while measuring") {
    setTimeout(() => abort.abort(), 700);
  }
  const result = await runPeerPing(request, abort.signal);
  await new Promise((resolve) => setTimeout(resolve, 100));
  rendezvous.close();
  peer.close();
  silent.close();
  const shown =
    result.state === "complete"
      ? { ...result, pingMs: typeof result.pingMs, jitterMs: typeof result.jitterMs }
      : result;
  return mask(
    {
      name,
      firstRegister: registers[0] ?? null,
      registers: name === "manifest timeout" || name === "cancelled while registering" ? "some" : registers.length,
      pings,
      answers,
      result: shown,
    },
    clientPort,
  );
}

async function main() {
  const out = {
    authorize: authorize.map((input) => ({ input, url: authorizeUrl(input) })),
    callbacks: callbacks.map((url) => ({ url, answer: readCallback(url, "s") })),
    listener: await listenerAnswers(),
    summaries: summaries(),
    hostPorts: hostPorts.map((address) => ({ address, split: splitHostPort(address) })),
    pingFailures: [] as unknown[],
    pings: [] as unknown[],
  };
  for (const address of ["nope", "[::1]:0", "host:99999", "nonexistent.invalid:5000"]) {
    out.pingFailures.push({
      address,
      result: await runPeerPing({ probeId: "p", playerId: "me", token: "t", secret: "s", rendezvousAddr: address }),
    });
  }
  for (const name of [
    "normal",
    "peers",
    "no samples",
    "manifest timeout",
    "cancelled while registering",
    "cancelled while measuring",
  ]) {
    out.pings.push(await pingScenario(name));
  }
  // eslint-disable-next-line no-console
  console.log(JSON.stringify(out, null, 1));
}

void main();
