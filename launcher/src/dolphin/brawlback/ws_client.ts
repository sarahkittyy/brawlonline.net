// A small WebSocket client (RFC 6455) for Brawlback's server: text messages both ways, pings
// answered, nothing else. The launcher's main process (Electron's Node 20) has no WebSocket of its
// own, and this is all the server's JSON protocol needs.

import { createHash, randomBytes } from "crypto";
import http from "http";
import https from "https";
import type { Duplex } from "stream";

const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/** The server's messages are small JSON; one this long is not ours to buffer. */
export const MAX_MESSAGE_BYTES = 4 * 1024 * 1024;

const OP_CONTINUATION = 0x0;
const OP_TEXT = 0x1;
const OP_BINARY = 0x2;
const OP_CLOSE = 0x8;
const OP_PING = 0x9;
const OP_PONG = 0xa;

/** One frame to send. Clients mask every frame (`mask` true); the test server does not. */
export function encodeFrame(opcode: number, payload: Buffer, mask: boolean): Buffer {
  const length = payload.length;
  const lengthBytes = length < 126 ? 0 : length < 65536 ? 2 : 8;
  const header = Buffer.alloc(2 + lengthBytes + (mask ? 4 : 0));
  header[0] = 0x80 | opcode;
  const maskBit = mask ? 0x80 : 0;
  if (lengthBytes === 0) {
    header[1] = maskBit | length;
  } else if (lengthBytes === 2) {
    header[1] = maskBit | 126;
    header.writeUInt16BE(length, 2);
  } else {
    header[1] = maskBit | 127;
    header.writeBigUInt64BE(BigInt(length), 2);
  }
  if (!mask) {
    return Buffer.concat([header, payload]);
  }
  const key = randomBytes(4);
  key.copy(header, 2 + lengthBytes);
  const masked = Buffer.alloc(length);
  for (let i = 0; i < length; i++) {
    masked[i] = payload[i] ^ key[i & 3];
  }
  return Buffer.concat([header, masked]);
}

export type Frame = { fin: boolean; opcode: number; payload: Buffer };

/**
 * Takes whole frames off the front of `buffer`: the frames, and what is left (a partial frame).
 * Throws on a frame longer than `maxBytes`.
 */
export function decodeFrames(buffer: Buffer, maxBytes = MAX_MESSAGE_BYTES): { frames: Frame[]; rest: Buffer } {
  const frames: Frame[] = [];
  let offset = 0;
  for (;;) {
    if (buffer.length - offset < 2) {
      break;
    }
    const first = buffer[offset];
    const second = buffer[offset + 1];
    const masked = (second & 0x80) !== 0;
    let length = second & 0x7f;
    let header = 2;
    if (length === 126) {
      if (buffer.length - offset < 4) {
        break;
      }
      length = buffer.readUInt16BE(offset + 2);
      header = 4;
    } else if (length === 127) {
      if (buffer.length - offset < 10) {
        break;
      }
      const big = buffer.readBigUInt64BE(offset + 2);
      if (big > BigInt(maxBytes)) {
        throw new Error("WebSocket frame too long");
      }
      length = Number(big);
      header = 10;
    }
    if (length > maxBytes) {
      throw new Error("WebSocket frame too long");
    }
    const total = header + (masked ? 4 : 0) + length;
    if (buffer.length - offset < total) {
      break;
    }
    let payload = buffer.subarray(offset + header + (masked ? 4 : 0), offset + total);
    if (masked) {
      const key = buffer.subarray(offset + header, offset + header + 4);
      const clear = Buffer.alloc(length);
      for (let i = 0; i < length; i++) {
        clear[i] = payload[i] ^ key[i & 3];
      }
      payload = clear;
    }
    frames.push({ fin: (first & 0x80) !== 0, opcode: first & 0x0f, payload: Buffer.from(payload) });
    offset += total;
  }
  return { frames, rest: buffer.subarray(offset) };
}

export type WsHandlers = {
  onMessage: (text: string) => void;
  /** Once, when the connection is gone (closed by either side, or failed after it opened). */
  onClose: (reason: string) => void;
};

export type WsConnection = {
  send(text: string): boolean;
  close(): void;
};

/**
 * Opens `url` (ws:// or wss://). Resolves once the server accepted the upgrade; rejects when it
 * does not (the HTTP status, a network error, or `timeoutMs`).
 */
export function openWebSocket(url: string, handlers: WsHandlers, timeoutMs = 15_000): Promise<WsConnection> {
  return new Promise((resolve, reject) => {
    const target = new URL(url);
    const secure = target.protocol === "wss:";
    if (!secure && target.protocol !== "ws:") {
      reject(new Error(`Not a WebSocket address: ${target.protocol}`));
      return;
    }
    const key = randomBytes(16).toString("base64");
    const request = (secure ? https : http).request({
      host: target.hostname,
      port: target.port || (secure ? 443 : 80),
      path: `${target.pathname}${target.search}`,
      headers: {
        Connection: "Upgrade",
        Upgrade: "websocket",
        "Sec-WebSocket-Key": key,
        "Sec-WebSocket-Version": "13",
      },
      timeout: timeoutMs,
    });
    let settled = false;
    const fail = (err: Error) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
      request.destroy();
    };
    request.on("timeout", () => fail(new Error("Connecting timed out")));
    request.on("error", (err) => fail(err));
    request.on("response", (response) => {
      response.resume();
      fail(new Error(`The server answered HTTP ${response.statusCode ?? 0} instead of opening the connection`));
    });
    request.on("upgrade", (response, socket: Duplex, head: Buffer) => {
      const accept = createHash("sha1")
        .update(key + GUID)
        .digest("base64");
      if (response.headers["sec-websocket-accept"] !== accept) {
        socket.destroy();
        fail(new Error("The server's WebSocket handshake is not valid"));
        return;
      }
      settled = true;
      // The handshake's timeout must not end a quiet connection.
      (socket as Duplex & { setTimeout?: (ms: number) => void }).setTimeout?.(0);
      let buffered: Buffer = head;
      let message: Buffer[] = [];
      let messageBytes = 0;
      let closed = false;
      const finish = (reason: string) => {
        if (closed) {
          return;
        }
        closed = true;
        socket.destroy();
        handlers.onClose(reason);
      };
      const write = (opcode: number, payload: Buffer) => {
        if (closed || socket.destroyed) {
          return false;
        }
        socket.write(encodeFrame(opcode, payload, true));
        return true;
      };
      const onData = (chunk: Buffer) => {
        if (closed) {
          return;
        }
        let frames: Frame[];
        try {
          const decoded = decodeFrames(buffered.length > 0 ? Buffer.concat([buffered, chunk]) : chunk);
          frames = decoded.frames;
          buffered = decoded.rest;
        } catch (err) {
          finish(err instanceof Error ? err.message : String(err));
          return;
        }
        for (const frame of frames) {
          if (frame.opcode === OP_PING) {
            write(OP_PONG, frame.payload);
          } else if (frame.opcode === OP_CLOSE) {
            write(OP_CLOSE, frame.payload.subarray(0, 2));
            finish("closed by the server");
            return;
          } else if (frame.opcode === OP_TEXT || frame.opcode === OP_BINARY || frame.opcode === OP_CONTINUATION) {
            messageBytes += frame.payload.length;
            if (messageBytes > MAX_MESSAGE_BYTES) {
              finish("WebSocket message too long");
              return;
            }
            message.push(frame.payload);
            if (frame.fin) {
              const text = Buffer.concat(message).toString("utf8");
              message = [];
              messageBytes = 0;
              try {
                handlers.onMessage(text);
              } catch {
                // A handler's failure is its own; the connection goes on.
              }
            }
          }
        }
      };
      socket.on("data", onData);
      socket.on("error", (err: Error) => finish(err.message));
      socket.on("close", () => finish("connection lost"));
      resolve({
        send: (text) => write(OP_TEXT, Buffer.from(text, "utf8")),
        close: () => {
          write(OP_CLOSE, Buffer.alloc(0));
          finish("closed");
        },
      });
      // What the server sent right behind its handshake, once the caller has the connection: a
      // message handled before `resolve`'s caller runs would find it without one.
      if (head.length > 0) {
        buffered = Buffer.alloc(0);
        socket.pause();
        setImmediate(() => {
          onData(head);
          socket.resume();
        });
      }
    });
    request.end();
  });
}
