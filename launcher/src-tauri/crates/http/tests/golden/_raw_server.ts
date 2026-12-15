/**
 * The raw server of the golden scripts: it records every request's bytes exactly as they arrive (the head
 * and the body, by connection and port) and answers each with the bytes a case scripts. Over TLS it also
 * records the ALPN protocols each client offered. Shared by node_stacks.golden.ts and the Electron runner
 * (electron_net.golden.js requires its compiled twin, written out by node_stacks.golden.ts).
 */
import crypto from "crypto";
import net from "net";
import tls from "tls";

export type Answer = { raw: string; then?: "close" | "keep" | "hang" | "destroy" | "end-later"; pauseMs?: number };

export type Recorded = { conn: number; port: number; bytes: string };

/** A DER element. */
function der(tag: number, content: Buffer): Buffer {
  const n = content.length;
  let length: Buffer;
  if (n < 0x80) {
    length = Buffer.from([n]);
  } else if (n < 0x100) {
    length = Buffer.from([0x81, n]);
  } else {
    length = Buffer.from([0x82, n >> 8, n & 0xff]);
  }
  return Buffer.concat([Buffer.from([tag]), length, content]);
}

function oid(text: string): Buffer {
  const parts = text.split(".").map(Number);
  const bytes = [40 * parts[0] + parts[1]];
  for (const part of parts.slice(2)) {
    const piece = [part & 0x7f];
    let rest = Math.floor(part / 128);
    while (rest > 0) {
      piece.unshift((rest & 0x7f) | 0x80);
      rest = Math.floor(rest / 128);
    }
    bytes.push(...piece);
  }
  return der(0x06, Buffer.from(bytes));
}

const seq = (...items: Buffer[]) => der(0x30, Buffer.concat(items));

/** A self-signed P-256 certificate for 127.0.0.1, made fresh: { key, cert } in PEM. */
export function testCertificate(): { key: string; cert: string } {
  const { privateKey, publicKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });
  const algorithm = seq(oid("1.2.840.10045.4.3.2"));
  const name = seq(der(0x31, seq(oid("2.5.4.3"), der(0x0c, Buffer.from("127.0.0.1")))));
  const san = seq(oid("2.5.29.17"), der(0x04, seq(der(0x87, Buffer.from([127, 0, 0, 1])))));
  const tbs = seq(
    der(0xa0, der(0x02, Buffer.from([2]))),
    der(0x02, Buffer.from([1])),
    algorithm,
    name,
    seq(der(0x17, Buffer.from("250101000000Z")), der(0x17, Buffer.from("350101000000Z"))),
    name,
    publicKey.export({ type: "spki", format: "der" }),
    der(0xa3, seq(san)),
  );
  const signature = crypto.sign("sha256", tbs, privateKey);
  const cert = seq(tbs, algorithm, der(0x03, Buffer.concat([Buffer.from([0]), signature])));
  const lines = cert.toString("base64").match(/.{1,64}/g) ?? [];
  return {
    key: privateKey.export({ type: "pkcs8", format: "pem" }).toString(),
    cert: `-----BEGIN CERTIFICATE-----\n${lines.join("\n")}\n-----END CERTIFICATE-----\n`,
  };
}

/** Where a request that has arrived in `buffer` ends, or -1 while it is incomplete. */
export function requestEnd(buffer: Buffer): number {
  const headEnd = buffer.indexOf("\r\n\r\n", 0, "latin1");
  if (headEnd < 0) {
    return -1;
  }
  const head = buffer.subarray(0, headEnd).toString("latin1");
  const lines = head.split("\r\n").slice(1);
  const value = (name: string) =>
    lines.filter((line) => line.toLowerCase().startsWith(`${name}:`)).map((line) => line.slice(name.length + 1).trim());
  let at = headEnd + 4;
  if (value("transfer-encoding").some((v) => v.toLowerCase().includes("chunked"))) {
    for (;;) {
      const lineEnd = buffer.indexOf("\r\n", at, "latin1");
      if (lineEnd < 0) {
        return -1;
      }
      const size = parseInt(buffer.subarray(at, lineEnd).toString("latin1"), 16);
      at = lineEnd + 2;
      if (size === 0) {
        // Trailers, then an empty line.
        for (;;) {
          const end = buffer.indexOf("\r\n", at, "latin1");
          if (end < 0) {
            return -1;
          }
          const empty = end === at;
          at = end + 2;
          if (empty) {
            return at;
          }
        }
      }
      at += size + 2;
      if (at > buffer.length) {
        return -1;
      }
    }
  }
  const length = Number(value("content-length")[0] ?? "0");
  return buffer.length >= at + length ? at + length : -1;
}

export class RawServer {
  readonly recorded: Recorded[] = [];
  readonly alpn: (string[] | null)[] = [];
  private answers: Answer[] = [];
  private sockets = new Set<net.Socket>();
  private servers: net.Server[] = [];
  private conns = 0;
  /** The local ports of the warm-up connections: not a case's (one can reach the server late). */
  private warmed = new Set<number>();

  /** Listens on each of `ports` (plain, or TLS with ALPN recorded). */
  async listen(ports: number[], secure: { key: string; cert: string } | null, noAlpn = false): Promise<void> {
    for (const [index, port] of ports.entries()) {
      const server = secure
        ? tls.createServer({
            key: secure.key,
            cert: secure.cert,
            // (without a callback the server answers no ALPN at all: the client speaks HTTP/1.1)
            ALPNCallback: noAlpn
              ? undefined
              : ({ protocols }) => {
                  this.alpn.push([...protocols]);
                  return protocols.includes("http/1.1") ? "http/1.1" : undefined;
                },
          })
        : net.createServer();
      server.on(secure ? "secureConnection" : "connection", (socket: net.Socket) => this.serve(socket, index));
      server.on("tlsClientError", () => undefined);
      await new Promise<void>((resolve, reject) => {
        server.once("error", reject);
        server.listen(port, "127.0.0.1", () => resolve());
      });
      this.servers.push(server);
      this.warmed.add(await warm(port));
    }
  }

  /** The next case: its answers, in the order requests arrive. */
  start(answers: Answer[]): void {
    this.answers = [...answers];
    this.recorded.length = 0;
    this.alpn.length = 0;
    this.conns = 0;
  }

  /** Ends every connection still open (a case's kept connections). */
  async endAll(): Promise<void> {
    for (const socket of this.sockets) {
      socket.destroy();
    }
    this.sockets.clear();
    await new Promise((resolve) => setTimeout(resolve, 300));
  }

  async close(): Promise<void> {
    await this.endAll();
    await Promise.all(this.servers.map((server) => new Promise((resolve) => server.close(resolve))));
    this.servers = [];
  }

  private serve(socket: net.Socket, port: number): void {
    if (socket.remotePort !== undefined && this.warmed.has(socket.remotePort)) {
      socket.destroy();
      return;
    }
    const conn = this.conns++;
    this.sockets.add(socket);
    socket.on("close", () => this.sockets.delete(socket));
    socket.on("error", () => undefined);
    let buffer = Buffer.alloc(0);
    let busy = false;
    const next = async () => {
      if (busy) {
        return;
      }
      busy = true;
      for (;;) {
        const end = requestEnd(buffer);
        if (end < 0) {
          break;
        }
        this.recorded.push({ conn, port, bytes: buffer.subarray(0, end).toString("latin1") });
        buffer = buffer.subarray(end);
        const answer = this.answers.shift() ?? { raw: "HTTP/1.1 599 No Answer Scripted\r\nContent-Length: 0\r\n\r\n" };
        if (answer.then === "hang") {
          continue;
        }
        if (answer.then === "destroy") {
          socket.destroy();
          break;
        }
        const raw = Buffer.from(answer.raw, "latin1");
        if (answer.pauseMs) {
          // The head first, the rest after a pause (a body that comes late).
          const cut = raw.indexOf("\r\n\r\n", 0, "latin1") + 4;
          socket.write(raw.subarray(0, cut));
          await new Promise((resolve) => setTimeout(resolve, answer.pauseMs));
          socket.write(raw.subarray(cut));
        } else {
          socket.write(raw);
        }
        if (answer.then === undefined || answer.then === "close") {
          socket.end();
          break;
        }
        if (answer.then === "end-later") {
          setTimeout(() => socket.destroy(), 1000);
        }
      }
      busy = false;
    };
    socket.on("data", (data: Buffer) => {
      buffer = Buffer.concat([buffer, data]);
      void next();
    });
  }
}

let warmFailures = 0;

/** How many first connections `warm` made again in this run. */
export function warmRetries(): number {
  return warmFailures;
}

/**
 * Makes a first connection to a listener on 127.0.0.1 that was just opened, and closes it, before a case uses the
 * listener: this PC at times drops the first connection to a new listener (PORTING.md, the test gotchas). A try
 * that is not through in 2 s is given up and made again after 1 s (at most 30 times); each is counted and said on
 * stderr.
 * The server sees a connection that sends nothing and closes; its local port is the answer (RawServer leaves it
 * out of its connections, which it numbers).
 */
export async function warm(port: number): Promise<number> {
  for (let tries = 0; tries < 30; tries++) {
    let localPort = 0;
    const why = await new Promise<string>((resolve) => {
      const socket = net.connect({ port, host: "127.0.0.1" });
      const timer = setTimeout(() => {
        socket.destroy();
        resolve("not connected in 2 s");
      }, 2000);
      socket.once("connect", () => {
        clearTimeout(timer);
        localPort = socket.localPort ?? 0;
        socket.destroy();
        resolve("");
      });
      socket.once("error", (err) => {
        clearTimeout(timer);
        socket.destroy();
        resolve(`connect: ${err.message}`);
      });
    });
    if (!why) {
      return localPort;
    }
    warmFailures++;
    process.stderr.write(`warm: a first connection to 127.0.0.1:${port} did not get through: ${why}; trying again\n`);
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
  throw new Error(`warm: no connection to 127.0.0.1:${port} got through in 30 tries`);
}

/** The first port from `from` at which `count` ports in a row can be listened on. */
export async function freePorts(from: number, count: number): Promise<number> {
  for (let port = from; port < from + 200; port += count) {
    const held: net.Server[] = [];
    let ok = true;
    for (let i = 0; i < count && ok; i++) {
      const server = net.createServer();
      ok = await new Promise<boolean>((resolve) => {
        server.once("error", () => resolve(false));
        server.listen(port + i, "127.0.0.1", () => resolve(true));
      });
      if (ok) {
        held.push(server);
      }
    }
    await Promise.all(held.map((server) => new Promise((resolve) => server.close(resolve))));
    if (ok) {
      return port;
    }
  }
  throw new Error(`no ${count} free ports from ${from}`);
}

/** A thrown value as the golden files describe it. */
export function describe(err: unknown, depth = 0): unknown {
  if (err === null || typeof err !== "object" || depth > 4) {
    return { value: String(err) };
  }
  const e = err as { name?: unknown; message?: unknown; code?: unknown; cause?: unknown; errors?: unknown };
  const out: Record<string, unknown> = { name: e.name, message: e.message };
  if (e.code !== undefined) {
    out.code = e.code;
  }
  if (Array.isArray(e.errors)) {
    out.errors = e.errors.map((inner) => describe(inner, depth + 1));
  }
  if (e.cause !== undefined) {
    out.cause = describe(e.cause, depth + 1);
  }
  return out;
}
