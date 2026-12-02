// The connection check Brawlback's matchmaking asks for before it makes a match (`match_probe`):
// both candidates register one UDP socket with the server's rendezvous, learn each other's
// address from its manifest, and ping each other directly. As Brawlback's client does it
// (src-tauri/src/lib.rs run_peer_ping): ten pings 120 ms apart, the median round trip reported.

import dgram from "dgram";
import dns from "dns";
import net from "net";

export type PeerPingRequest = {
  probeId: string;
  playerId: string;
  token: string;
  secret: string;
  rendezvousAddr: string;
};

export type PeerPingResult =
  | { state: "complete"; pingMs: number; jitterMs: number; lossPercent: number }
  | { state: "unavailable"; reason: string };

const REGISTRATION_MS = 4000;
const REGISTRATION_EVERY_MS = 200;
const MEASUREMENT_MS = 2200;
const PINGS = 10;
const PING_EVERY_MS = 120;

/** `host:port` or `[v6]:port`. */
export function splitHostPort(address: string): { host: string; port: number } | null {
  const match = /^\[([^\]]+)\]:(\d+)$/.exec(address) ?? /^([^:]+):(\d+)$/.exec(address);
  if (!match) {
    return null;
  }
  const port = Number(match[2]);
  return port > 0 && port < 65536 ? { host: match[1], port } : null;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

function parseJson(data: Buffer): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(data.toString("utf8"));
    return isRecord(value) ? value : null;
  } catch {
    return null;
  }
}

/** The address this computer reaches `host` from (what the peers on the same network use). */
function routedAddress(host: string, port: number, family: 4 | 6): Promise<string | null> {
  return new Promise((resolve) => {
    const probe = dgram.createSocket(family === 6 ? "udp6" : "udp4");
    probe.once("error", () => {
      probe.close();
      resolve(null);
    });
    probe.connect(port, host, () => {
      const { address } = probe.address();
      probe.close();
      resolve(address);
    });
  });
}

/** The round trips' median, their mean step (jitter) and the share lost, worst peer first. */
export function summarize(samples: ReadonlyMap<string, { nonce: number; micros: number }[]>, sent: number) {
  let median = 0;
  let jitter = 0;
  let loss = 0;
  for (const peer of samples.values()) {
    const ordered = [...peer].sort((a, b) => a.nonce - b.nonce);
    const trips = ordered.map((sample) => sample.micros).sort((a, b) => a - b);
    median = Math.max(median, trips[Math.floor(trips.length / 2)]);
    if (ordered.length > 1) {
      let steps = 0;
      for (let i = 1; i < ordered.length; i++) {
        steps += Math.abs(ordered[i].micros - ordered[i - 1].micros);
      }
      jitter = Math.max(jitter, Math.floor(steps / (ordered.length - 1)));
    }
    const count = Math.max(1, sent);
    loss = Math.max(loss, Math.floor(((count - ordered.length) * 100 + Math.floor(count / 2)) / count));
  }
  return {
    pingMs: Math.floor((median + 500) / 1000),
    jitterMs: Math.floor((jitter + 500) / 1000),
    lossPercent: loss,
  };
}

/** Runs one connection check. Never rejects: a check that can't be made is `unavailable`. */
export async function runPeerPing(request: PeerPingRequest, signal?: AbortSignal): Promise<PeerPingResult> {
  const unavailable = (reason: string): PeerPingResult => ({ state: "unavailable", reason });
  const target = splitHostPort(request.rendezvousAddr);
  if (!target) {
    return unavailable("rendezvous address is not valid");
  }
  let host = target.host;
  let family: 4 | 6 = net.isIPv6(host) ? 6 : 4;
  if (!net.isIP(host)) {
    try {
      const found = await dns.promises.lookup(host);
      host = found.address;
      family = found.family === 6 ? 6 : 4;
    } catch {
      return unavailable("rendezvous address could not be resolved");
    }
  }
  const localIp = await routedAddress(host, target.port, family);
  if (!localIp) {
    return unavailable("rendezvous route failed");
  }
  const socket = dgram.createSocket(family === 6 ? "udp6" : "udp4");
  try {
    await new Promise<void>((resolve, reject) => {
      socket.once("error", reject);
      socket.bind(0, () => resolve());
    });
  } catch {
    socket.close();
    return unavailable("measurement socket bind failed");
  }
  socket.on("error", () => undefined);
  const localEndpoint = family === 6 ? `[${localIp}]:${socket.address().port}` : `${localIp}:${socket.address().port}`;

  const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
  const peers: { host: string; port: number; key: string }[] = [];
  const sentAt = new Map<string, bigint>();
  const samples = new Map<string, { nonce: number; micros: number }[]>();
  const send = (payload: object, port: number, address: string) =>
    socket.send(Buffer.from(JSON.stringify(payload)), port, address, () => undefined);

  socket.on("message", (data, source) => {
    const packet = parseJson(data);
    if (!packet) {
      return;
    }
    if (packet.type === "manifest" && packet.match_id === request.probeId && peers.length === 0) {
      const players = Array.isArray(packet.players) ? packet.players : [];
      for (const player of players) {
        if (!isRecord(player) || player.player_id === request.playerId || typeof player.endpoint !== "string") {
          continue;
        }
        const endpoint = splitHostPort(player.endpoint);
        // Only addresses, never names: the manifest is the server's word about the other player.
        if (endpoint && net.isIP(endpoint.host) && peers.length < 3) {
          const key = `${endpoint.host}:${endpoint.port}`;
          peers.push({ ...endpoint, key });
          samples.set(key, []);
        }
      }
      return;
    }
    if (packet.probe_id !== request.probeId || packet.secret !== request.secret) {
      return;
    }
    const nonce = packet.nonce;
    if (typeof nonce !== "number" || !Number.isInteger(nonce)) {
      return;
    }
    if (packet.type === "ping") {
      send({ type: "pong", probe_id: request.probeId, secret: request.secret, nonce }, source.port, source.address);
    } else if (packet.type === "pong") {
      const key = `${source.address}:${source.port}`;
      const started = sentAt.get(`${key}/${nonce}`);
      const list = samples.get(key);
      if (started !== undefined && list) {
        sentAt.delete(`${key}/${nonce}`);
        list.push({ nonce, micros: Number((process.hrtime.bigint() - started) / 1000n) });
      }
    }
  });

  try {
    const registration = {
      type: "register",
      match_id: request.probeId,
      player_id: request.playerId,
      token: request.token,
      local_endpoint: localEndpoint,
    };
    const registerUntil = Date.now() + REGISTRATION_MS;
    while (peers.length === 0) {
      if (signal?.aborted) {
        return unavailable("cancelled");
      }
      if (Date.now() >= registerUntil) {
        return unavailable("rendezvous manifest timed out");
      }
      send(registration, target.port, host);
      await sleep(REGISTRATION_EVERY_MS);
    }
    const measureUntil = Date.now() + MEASUREMENT_MS;
    let nonce = 0;
    while (Date.now() < measureUntil) {
      if (signal?.aborted) {
        return unavailable("cancelled");
      }
      if (nonce < PINGS) {
        nonce++;
        for (const peer of peers) {
          sentAt.set(`${peer.key}/${nonce}`, process.hrtime.bigint());
          send({ type: "ping", probe_id: request.probeId, secret: request.secret, nonce }, peer.port, peer.host);
        }
      }
      await sleep(PING_EVERY_MS);
    }
    if ([...samples.values()].some((list) => list.length === 0)) {
      return unavailable("one or more peers returned no samples");
    }
    return { state: "complete", ...summarize(samples, nonce) };
  } finally {
    socket.close();
  }
}
