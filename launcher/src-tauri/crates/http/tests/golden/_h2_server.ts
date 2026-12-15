/**
 * The raw HTTP/2 server of electron_h2.golden.ts: TLS on 127.0.0.1, h2 picked through ALPN, and every frame a
 * client sends recorded decoded: the connection preface, each frame's type, flags and stream, SETTINGS pairs in
 * order, WINDOW_UPDATE increments, HEADERS as the ordered list of fields after HPACK decoding together with the
 * header block's raw bytes, DATA lengths and bytes, RST_STREAM and GOAWAY codes, PING data. Each request (a
 * stream once its END_STREAM has arrived) is answered with the case's next scripted answer, in arrival order.
 * A connection on which the client did not pick h2 is served as HTTP/1.1 from the same answers (`raw`).
 */
import tls from "tls";

import { HUFFMAN } from "./_huffman";
import { requestEnd, warm } from "./_raw_server";

/** What the server does with a request. */
export type H2Answer = {
  status?: number;
  headers?: [string, string][];
  /** latin1; sent in DATA frames of at most 16384 bytes, or as the given pieces. */
  body?: string;
  pieces?: string[];
  trailers?: [string, string][];
  /** A 1xx HEADERS before the answer. */
  informational?: number;
  /** The answer's header block split into HEADERS and a CONTINUATION. */
  continuation?: boolean;
  /** RST_STREAM with this code instead of the answer. */
  rst?: number;
  /** The head and the first piece, then RST_STREAM with this code. */
  rstAfterHead?: number;
  /** GOAWAY instead of the answer: the last stream id taken ("before": the one before this stream). */
  goaway?: { last: "this" | "before"; code: number };
  /** After the answer, GOAWAY naming this stream as the last. */
  goawayAfter?: number;
  /** These bytes (latin1) on the connection instead of an answer. */
  raw?: string;
  /** The connection destroyed instead of an answer. */
  destroy?: boolean;
  /** No answer. */
  hang?: boolean;
  /** The head and the first piece, then nothing more. */
  hangAfterHead?: boolean;
  /** Wait this long before answering. */
  delayMs?: number;
};

export type H2Frame = Record<string, unknown> & { conn: number; port: number };

const STATIC: [string, string][] = [
  [":authority", ""],
  [":method", "GET"],
  [":method", "POST"],
  [":path", "/"],
  [":path", "/index.html"],
  [":scheme", "http"],
  [":scheme", "https"],
  [":status", "200"],
  [":status", "204"],
  [":status", "206"],
  [":status", "304"],
  [":status", "400"],
  [":status", "404"],
  [":status", "500"],
  ["accept-charset", ""],
  ["accept-encoding", "gzip, deflate"],
  ["accept-language", ""],
  ["accept-ranges", ""],
  ["accept", ""],
  ["access-control-allow-origin", ""],
  ["age", ""],
  ["allow", ""],
  ["authorization", ""],
  ["cache-control", ""],
  ["content-disposition", ""],
  ["content-encoding", ""],
  ["content-language", ""],
  ["content-length", ""],
  ["content-location", ""],
  ["content-range", ""],
  ["content-type", ""],
  ["cookie", ""],
  ["date", ""],
  ["etag", ""],
  ["expect", ""],
  ["expires", ""],
  ["from", ""],
  ["host", ""],
  ["if-match", ""],
  ["if-modified-since", ""],
  ["if-none-match", ""],
  ["if-range", ""],
  ["if-unmodified-since", ""],
  ["last-modified", ""],
  ["link", ""],
  ["location", ""],
  ["max-forwards", ""],
  ["proxy-authenticate", ""],
  ["proxy-authorization", ""],
  ["range", ""],
  ["referer", ""],
  ["refresh", ""],
  ["retry-after", ""],
  ["server", ""],
  ["set-cookie", ""],
  ["strict-transport-security", ""],
  ["transfer-encoding", ""],
  ["user-agent", ""],
  ["vary", ""],
  ["via", ""],
  ["www-authenticate", ""],
];

const HUFFMAN_SYMBOLS = new Map<string, number>(HUFFMAN.map(([bits, code], symbol) => [`${bits}:${code}`, symbol]));

function huffmanDecode(bytes: Buffer): Buffer {
  const out: number[] = [];
  let code = 0;
  let bits = 0;
  for (const byte of bytes) {
    for (let i = 7; i >= 0; i--) {
      code = code * 2 + ((byte >> i) & 1);
      bits++;
      const symbol = HUFFMAN_SYMBOLS.get(`${bits}:${code}`);
      if (symbol !== undefined) {
        if (symbol === 256) {
          throw new Error("EOS in a Huffman string");
        }
        out.push(symbol);
        code = 0;
        bits = 0;
      }
    }
  }
  if (bits > 7 || code !== 2 ** bits - 1) {
    throw new Error("bad Huffman padding");
  }
  return Buffer.from(out);
}

/** An HPACK decoder (RFC 7541) with its dynamic table. */
export class HpackDecoder {
  private dynamic: [string, string][] = [];
  private size = 0;
  private max = 4096;
  /** What each field was: "indexed", "literal-indexed", "literal", "never". */
  kinds: string[] = [];

  private entry(index: number): [string, string] {
    if (index >= 1 && index <= STATIC.length) {
      return STATIC[index - 1];
    }
    const found = this.dynamic[index - STATIC.length - 1];
    if (!found) {
      throw new Error(`no table entry ${index}`);
    }
    return found;
  }

  private evict(): void {
    while (this.size > this.max) {
      const [name, value] = this.dynamic.pop() as [string, string];
      this.size -= name.length + value.length + 32;
    }
  }

  decode(block: Buffer): [string, string][] {
    const out: [string, string][] = [];
    this.kinds = [];
    let at = 0;
    const integer = (prefix: number): number => {
      const mask = 2 ** prefix - 1;
      let value = block[at++] & mask;
      if (value < mask) {
        return value;
      }
      let shift = 0;
      for (;;) {
        const byte = block[at++];
        value += (byte & 0x7f) * 2 ** shift;
        shift += 7;
        if ((byte & 0x80) === 0) {
          return value;
        }
      }
    };
    const string = (): string => {
      const huffman = (block[at] & 0x80) !== 0;
      const length = integer(7);
      const raw = block.subarray(at, at + length);
      at += length;
      return (huffman ? huffmanDecode(raw) : raw).toString("latin1");
    };
    while (at < block.length) {
      const first = block[at];
      if (first & 0x80) {
        out.push(this.entry(integer(7)));
        this.kinds.push("indexed");
      } else if (first & 0x40) {
        const index = integer(6);
        const name = index === 0 ? string() : this.entry(index)[0];
        const value = string();
        out.push([name, value]);
        this.kinds.push("literal-indexed");
        this.dynamic.unshift([name, value]);
        this.size += name.length + value.length + 32;
        this.evict();
      } else if (first & 0x20) {
        this.max = integer(5);
        this.evict();
        this.kinds.push(`table-size ${this.max}`);
      } else {
        const never = (first & 0x10) !== 0;
        const index = integer(4);
        const name = index === 0 ? string() : this.entry(index)[0];
        out.push([name, string()]);
        this.kinds.push(never ? "never" : "literal");
      }
    }
    return out;
  }
}

const TYPES = [
  "DATA",
  "HEADERS",
  "PRIORITY",
  "RST_STREAM",
  "SETTINGS",
  "PUSH_PROMISE",
  "PING",
  "GOAWAY",
  "WINDOW_UPDATE",
  "CONTINUATION",
];
export const PREFACE = "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

function frame(type: number, flags: number, stream: number, payload: Buffer): Buffer {
  const head = Buffer.alloc(9);
  head.writeUIntBE(payload.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(stream, 5);
  return Buffer.concat([head, payload]);
}

function hpackString(text: string): Buffer {
  const bytes = Buffer.from(text, "latin1");
  return Buffer.concat([hpackInteger(bytes.length, 7, 0), bytes]);
}

function hpackInteger(value: number, prefix: number, high: number): Buffer {
  const mask = 2 ** prefix - 1;
  if (value < mask) {
    return Buffer.from([high | value]);
  }
  const out = [high | mask];
  let rest = value - mask;
  while (rest >= 128) {
    out.push(rest % 128 | 0x80);
    rest = Math.floor(rest / 128);
  }
  out.push(rest);
  return Buffer.from(out);
}

/** The server's header blocks: literal fields without indexing, no Huffman (`:status` by its name's index). */
export function encodeHeaders(fields: [string, string][]): Buffer {
  return Buffer.concat(
    fields.map(([name, value]) =>
      name === ":status"
        ? Buffer.concat([Buffer.from([0x08]), hpackString(value)])
        : Buffer.concat([Buffer.from([0x00]), hpackString(name), hpackString(value)]),
    ),
  );
}

export type H2Options = {
  /** The server's SETTINGS, sent first on each connection. */
  settings?: [number, number][];
  /** "h2": h2 is picked when offered (else http/1.1); "h2-only": only h2. */
  alpn?: "h2" | "h2-only";
};

export class H2Server {
  readonly frames: H2Frame[] = [];
  readonly alpn: (string[] | null)[] = [];
  private answers: H2Answer[] = [];
  private sockets = new Set<tls.TLSSocket>();
  private servers: tls.Server[] = [];
  private conns = 0;
  private options: H2Options = {};

  async listen(ports: number[], secure: { key: string; cert: string }, options: H2Options = {}): Promise<void> {
    this.options = options;
    for (const [index, port] of ports.entries()) {
      const server = tls.createServer({
        key: secure.key,
        cert: secure.cert,
        ALPNCallback: ({ protocols }) => {
          this.alpn.push([...protocols]);
          if (protocols.includes("h2")) {
            return "h2";
          }
          return this.options.alpn !== "h2-only" && protocols.includes("http/1.1") ? "http/1.1" : undefined;
        },
      });
      server.on("secureConnection", (socket: tls.TLSSocket) => this.serve(socket, index));
      // (a connection still in its handshake would hold close() up)
      server.on("connection", (socket: tls.TLSSocket) => {
        this.sockets.add(socket);
        socket.on("close", () => this.sockets.delete(socket));
      });
      server.on("tlsClientError", () => undefined);
      await new Promise<void>((resolve, reject) => {
        server.once("error", reject);
        server.listen(port, "127.0.0.1", () => resolve());
      });
      this.servers.push(server);
      await warm(port);
    }
  }

  start(answers: H2Answer[]): void {
    this.answers = [...answers];
    this.frames.length = 0;
    this.alpn.length = 0;
    this.conns = 0;
  }

  async close(): Promise<void> {
    for (const socket of this.sockets) {
      socket.destroy();
    }
    this.sockets.clear();
    await new Promise((resolve) => setTimeout(resolve, 300));
    await Promise.all(
      this.servers.map(
        (server) =>
          new Promise((resolve) => {
            server.close(resolve);
            setTimeout(resolve, 3000);
          }),
      ),
    );
    this.servers = [];
  }

  private serve(socket: tls.TLSSocket, port: number): void {
    const conn = this.conns++;
    this.sockets.add(socket);
    socket.on("close", () => this.sockets.delete(socket));
    socket.on("error", () => undefined);
    if (socket.alpnProtocol !== "h2") {
      this.serveHttp1(socket, conn, port);
      return;
    }
    const record = (entry: Record<string, unknown>) => this.frames.push({ conn, port, ...entry });
    const decoder = new HpackDecoder();
    let buffer = Buffer.alloc(0);
    let prefaceSeen = false;
    let peerWindow = 65535;
    const open = new Map<number, { block: Buffer[]; endStream: boolean; headersDone: boolean }>();
    let queue: Promise<void> = Promise.resolve();
    const write = (bytes: Buffer) => {
      if (!socket.destroyed) {
        socket.write(bytes);
      }
    };
    write(
      frame(
        4,
        0,
        0,
        Buffer.concat(
          (this.options.settings ?? [[3, 100]]).map(([id, value]) => {
            const b = Buffer.alloc(6);
            b.writeUInt16BE(id, 0);
            b.writeUInt32BE(value, 2);
            return b;
          }),
        ),
      ),
    );
    const answerStream = (stream: number) => {
      const answer = this.answers.shift() ?? { status: 599 };
      queue = queue.then(() => this.answer(answer, stream, write, socket));
    };
    const onFrame = (type: number, flags: number, stream: number, payload: Buffer) => {
      const name = TYPES[type] ?? type;
      const entry: Record<string, unknown> = { type: name, flags, stream };
      let at = 0;
      let end = payload.length;
      if ((type === 0 || type === 1) && flags & 0x8) {
        entry.padding = payload[0];
        end -= payload[0];
        at = 1;
      }
      switch (type) {
        case 0: {
          const data = payload.subarray(at, end);
          entry.length = data.length;
          entry.data = data.length <= 256 ? data.toString("latin1") : `<${data.length} bytes>`;
          record(entry);
          if (data.length > 0) {
            // The whole window back at once, for the stream and the connection.
            const inc = Buffer.alloc(4);
            inc.writeUInt32BE(payload.length, 0);
            write(Buffer.concat([frame(8, 0, 0, inc), frame(8, 0, stream, inc)]));
          }
          if (flags & 0x1) {
            answerStream(stream);
          }
          return;
        }
        case 1:
        case 9: {
          if (type === 1 && flags & 0x20) {
            const dep = payload.readUInt32BE(at);
            entry.priority = { exclusive: dep >>> 31 === 1, dependency: dep & 0x7fffffff, weight: payload[at + 4] + 1 };
            at += 5;
          }
          const fragment = payload.subarray(at, end);
          const state =
            type === 1
              ? { block: [] as Buffer[], endStream: (flags & 0x1) !== 0, headersDone: false }
              : open.get(stream);
          if (!state) {
            record({ ...entry, error: "CONTINUATION without HEADERS" });
            return;
          }
          state.block.push(fragment);
          open.set(stream, state);
          if (flags & 0x4) {
            const block = Buffer.concat(state.block);
            entry.headers = decoder.decode(block);
            entry.kinds = decoder.kinds;
            entry.block = block.toString("hex");
            state.headersDone = true;
          } else {
            entry.fragment = fragment.toString("hex");
          }
          record(entry);
          if (flags & 0x4 && state.endStream) {
            answerStream(stream);
          }
          return;
        }
        case 2: {
          const dep = payload.readUInt32BE(0);
          entry.priority = { exclusive: dep >>> 31 === 1, dependency: dep & 0x7fffffff, weight: payload[4] + 1 };
          break;
        }
        case 3:
          entry.code = payload.readUInt32BE(0);
          break;
        case 4: {
          const pairs: [number, number][] = [];
          for (let i = 0; i + 6 <= payload.length; i += 6) {
            pairs.push([payload.readUInt16BE(i), payload.readUInt32BE(i + 2)]);
          }
          entry.settings = pairs;
          if (!(flags & 0x1)) {
            for (const [id, value] of pairs) {
              if (id === 4) {
                peerWindow = value;
              }
            }
            write(frame(4, 1, 0, Buffer.alloc(0)));
          }
          break;
        }
        case 6:
          entry.data = payload.toString("hex");
          if (!(flags & 0x1)) {
            write(frame(6, 1, 0, payload));
          }
          break;
        case 7:
          entry.last = payload.readUInt32BE(0) & 0x7fffffff;
          entry.code = payload.readUInt32BE(4);
          entry.debug = payload.subarray(8).toString("latin1");
          break;
        case 8:
          entry.increment = payload.readUInt32BE(0) & 0x7fffffff;
          break;
        default:
          entry.payload = payload.toString("hex");
      }
      record(entry);
    };
    void peerWindow;
    socket.on("data", (data: Buffer) => {
      buffer = Buffer.concat([buffer, data]);
      if (!prefaceSeen) {
        if (buffer.length < PREFACE.length) {
          return;
        }
        record({ preface: buffer.subarray(0, PREFACE.length).toString("latin1") });
        buffer = buffer.subarray(PREFACE.length);
        prefaceSeen = true;
      }
      while (buffer.length >= 9) {
        const length = buffer.readUIntBE(0, 3);
        if (buffer.length < 9 + length) {
          break;
        }
        const payload = buffer.subarray(9, 9 + length);
        onFrame(buffer[3], buffer[4], buffer.readUInt32BE(5) & 0x7fffffff, payload);
        buffer = buffer.subarray(9 + length);
      }
    });
  }

  private async answer(
    answer: H2Answer,
    stream: number,
    write: (bytes: Buffer) => void,
    socket: tls.TLSSocket,
  ): Promise<void> {
    if (answer.delayMs) {
      await new Promise((resolve) => setTimeout(resolve, answer.delayMs));
    }
    if (answer.hang) {
      return;
    }
    if (answer.destroy) {
      // After what the client sends at once has been read (its SETTINGS ACK): a connection closed with bytes
      // unread is reset, one closed without them is ended, and the client tells the two apart.
      setTimeout(() => socket.destroy(), 200);
      return;
    }
    if (answer.raw !== undefined) {
      write(Buffer.from(answer.raw, "latin1"));
      return;
    }
    const code = (value: number) => {
      const b = Buffer.alloc(4);
      b.writeUInt32BE(value, 0);
      return b;
    };
    if (answer.rst !== undefined) {
      write(frame(3, 0, stream, code(answer.rst)));
      return;
    }
    if (answer.goaway) {
      const last = answer.goaway.last === "this" ? stream : stream - 2;
      write(frame(7, 0, 0, Buffer.concat([code(Math.max(last, 0)), code(answer.goaway.code)])));
      return;
    }
    if (answer.informational) {
      write(frame(1, 0x4, stream, encodeHeaders([[":status", String(answer.informational)]])));
    }
    const body = Buffer.from(answer.body ?? "", "latin1");
    const pieces = answer.pieces?.map((p) => Buffer.from(p, "latin1")) ?? [];
    if (!answer.pieces) {
      for (let i = 0; i < body.length; i += 16384) {
        pieces.push(body.subarray(i, i + 16384));
      }
    }
    const fields: [string, string][] = [[":status", String(answer.status ?? 200)], ...(answer.headers ?? [])];
    const block = encodeHeaders(fields);
    const endAfterHead =
      pieces.length === 0 && !answer.trailers && answer.rstAfterHead === undefined && !answer.hangAfterHead;
    const headFlags = endAfterHead ? 0x1 : 0;
    if (answer.continuation && block.length > 1) {
      const cut = Math.floor(block.length / 2);
      write(frame(1, headFlags, stream, block.subarray(0, cut)));
      write(frame(9, 0x4, stream, block.subarray(cut)));
    } else {
      write(frame(1, headFlags | 0x4, stream, block));
    }
    if (answer.rstAfterHead !== undefined || answer.hangAfterHead) {
      if (pieces[0]) {
        write(frame(0, 0, stream, pieces[0]));
      }
      if (answer.rstAfterHead !== undefined) {
        write(frame(3, 0, stream, code(answer.rstAfterHead)));
      }
      return;
    }
    for (const [i, piece] of pieces.entries()) {
      write(frame(0, i === pieces.length - 1 && !answer.trailers ? 0x1 : 0, stream, piece));
    }
    if (answer.trailers) {
      write(frame(1, 0x5, stream, encodeHeaders(answer.trailers)));
    }
    if (answer.goawayAfter !== undefined) {
      write(frame(7, 0, 0, Buffer.concat([code(stream), code(answer.goawayAfter)])));
    }
  }

  /** A connection on which h2 was not picked: HTTP/1.1, each request recorded, answered with `raw` and closed. */
  private serveHttp1(socket: tls.TLSSocket, conn: number, port: number): void {
    let buffer = Buffer.alloc(0);
    socket.on("data", (data: Buffer) => {
      buffer = Buffer.concat([buffer, data]);
      const end = requestEnd(buffer);
      if (end < 0) {
        return;
      }
      this.frames.push({ conn, port, http1: buffer.subarray(0, end).toString("latin1") });
      buffer = buffer.subarray(end);
      const answer = this.answers.shift();
      socket.end(Buffer.from(answer?.raw ?? "HTTP/1.1 599 No Answer Scripted\r\nContent-Length: 0\r\n\r\n", "latin1"));
    });
  }
}
