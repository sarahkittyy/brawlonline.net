/**
 * Node's fetch as utils/download.ts uses it, against a server on 127.0.0.1, for src/node_fetch.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/node_fetch.golden.ts <scratch folder> > src-tauri/crates/common/tests/golden/node_fetch.json
 *
 * Each scenario: what the server answers (written here as the Rust test's server sends it, byte for byte), what it
 * was asked (the request line and headers in lowercase, the headers sorted; and `heads`, each request's head as it
 * arrived, byte for byte), how `download` ended (the error with
 * its causes) and the file. The server's port is written `<port>`, a port nothing listens on `<closed>`.
 * (Address family autoselection is off: with it, on the PC this was made on, Node gives up a connection to
 * 127.0.0.1 after 250 ms.)
 */
import fs from "fs";
import net from "net";
import path from "path";
import { download } from "utils/download";
import zlib from "zlib";

import { printGolden } from "./_lines";

net.setDefaultAutoSelectFamily(false);

const packed = zlib.gzipSync(Buffer.from("hello world"));
type Scenario = { name: string; path: string; before?: string; resume?: boolean; answers: string[]; closed?: boolean };
/** An answer is its head; `|` then the body (in hex after `|hex:`); `!` at the end: fewer bytes than promised. */
const SCENARIOS: Scenario[] = [
  {
    name: "a file",
    path: "/files/a%20b.zip?x=1",
    answers: ["HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\n|hello"],
  },
  {
    name: "the rest of a file",
    path: "/file",
    before: "hello",
    resume: true,
    answers: [
      "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes 5-10/11\r\ncontent-length: 6\r\nconnection: close\r\n\r\n| world",
    ],
  },
  {
    name: "a status with its own words",
    path: "/file",
    answers: ["HTTP/1.1 418 Odd Reason\r\ncontent-length: 0\r\nconnection: close\r\n\r\n|"],
  },
  {
    name: "a status without words",
    path: "/file",
    answers: ["HTTP/1.1 500 \r\ncontent-length: 0\r\nconnection: close\r\n\r\n|"],
  },
  { name: "204", path: "/file", answers: ["HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n|"] },
  {
    name: "gzip",
    path: "/file",
    answers: [
      `HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\ncontent-length: ${
        packed.length
      }\r\nconnection: close\r\n\r\n|hex:${packed.toString("hex")}`,
    ],
  },
  {
    name: "a redirect",
    path: "/old",
    answers: [
      "HTTP/1.1 302 Found\r\nlocation: /new?y=2\r\ncontent-length: 0\r\nconnection: close\r\n\r\n|",
      "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\n|hello",
    ],
  },
  {
    name: "the connection drops",
    path: "/file",
    answers: ["HTTP/1.1 200 OK\r\ncontent-length: 50\r\nconnection: close\r\n\r\n|hello!"],
  },
  {
    name: "the connection drops, resume",
    path: "/file",
    resume: true,
    answers: ["HTTP/1.1 200 OK\r\ncontent-length: 50\r\nconnection: close\r\n\r\n|hello!"],
  },
  { name: "nothing listens", path: "/file", answers: [], closed: true },
];

function describe(err: unknown, depth = 0): unknown {
  if (err === null || err === undefined || typeof err !== "object" || depth > 4) {
    return err ?? null;
  }
  const e = err as { name?: unknown; message?: unknown; code?: unknown; cause?: unknown };
  return {
    class: e.name === "TypeError" ? "TypeError" : "Error",
    name: e.name,
    message: e.message,
    ...(e.code === undefined ? {} : { code: e.code }),
    ...(e.cause === undefined ? {} : { cause: describe(e.cause, depth + 1) }),
  };
}

async function main(): Promise<void> {
  const scratch = fs.mkdtempSync(path.join(process.argv[2], "nf-"));
  let answers: string[] = [];
  const asked: string[][] = [];
  const heads: string[] = [];
  const server = net.createServer((socket) => {
    let head = "";
    socket.on("error", () => undefined);
    socket.on("data", (data) => {
      head += data.toString("latin1");
      if (!head.includes("\r\n\r\n")) {
        return;
      }
      heads.push(head);
      const lines = head
        .trimEnd()
        .split("\r\n")
        .map((line) => line.toLowerCase());
      asked.push([lines[0], ...lines.slice(1).sort()]);
      head = "";
      const answer = answers.shift() ?? "HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n|";
      const cut = answer.endsWith("!");
      const [top, body] = (cut ? answer.slice(0, -1) : answer).split("|");
      socket.write(top);
      socket.write(body.startsWith("hex:") ? Buffer.from(body.slice(4), "hex") : body);
      if (cut) {
        setTimeout(() => socket.destroy(), 300);
      } else {
        socket.end();
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as net.AddressInfo;
  const spare = net.createServer();
  await new Promise<void>((resolve) => spare.listen(0, "127.0.0.1", resolve));
  const closed = (spare.address() as net.AddressInfo).port;
  await new Promise<void>((resolve) => spare.close(() => resolve()));
  const plain = (text: string) => text.split(`:${port}`).join(":<port>").split(`:${closed}`).join(":<closed>");

  const cases: unknown[] = [];
  for (const [i, s] of SCENARIOS.entries()) {
    const file = path.join(scratch, `${i}.bin`);
    if (s.before !== undefined) {
      fs.writeFileSync(file, s.before);
    }
    answers = [...s.answers];
    asked.length = 0;
    heads.length = 0;
    let error: unknown = null;
    try {
      await download({
        url: `http://127.0.0.1:${s.closed ? closed : port}${s.path}`,
        destinationFile: file,
        resume: s.resume,
      });
    } catch (err) {
      error = JSON.parse(plain(JSON.stringify(describe(err))));
    }
    cases.push({
      ...s,
      asked: asked.map((lines) => lines.map(plain)),
      heads: heads.map(plain),
      error,
      after: fs.existsSync(file) ? fs.readFileSync(file).toString("latin1") : null,
    });
  }
  await new Promise<void>((resolve) => server.close(() => resolve()));
  fs.rmSync(scratch, { recursive: true, force: true });
  printGolden({ scenarios: cases });
}

void main();
