// Golden file for download.ts, execute_command.ts and fetch_latest_version.ts, which have no
// vitest file. download.ts against a raw local server (127.0.0.1 only) that keeps every request as
// it came (request line and headers in order) and answers each case its own way, the body in
// pieces 150 ms apart (one progress call each); execute_command.ts running Node itself with
// arguments that test the quoting, both output streams, exit codes, the environment and a missing
// program; fetch_latest_version.ts's answer and log line.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/small_files.golden.ts <scratch> > small_files.json
//
// Paths under the scratch folder are written as <root>, the server's port as <port>.

/* eslint-disable @typescript-eslint/no-var-requires */
import { createHash } from "crypto";
import fs from "fs";
import net from "net";
import path from "path";

// electron-log, kept: the default logger's info and the scoped loggers' calls.
const electronLog = require("electron-log");
const logLines: string[] = [];
for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
  electronLog[level] = (...args: unknown[]) => logLines.push(`${level} [] ${args.join(" ")}`);
}
electronLog.scope = (scope: string) =>
  Object.fromEntries(
    ["error", "warn", "info", "verbose", "debug", "silly", "log"].map((level) => [
      level,
      (...args: unknown[]) => logLines.push(`${level} [${scope}] ${args.join(" ")}`),
    ]),
  );
const { downloadLatestDolphin } = require("../../../../../src/dolphin/install/download");
const { executeCommand } = require("../../../../../src/dolphin/install/execute_command");
const { fetchLatestVersion } = require("../../../../../src/dolphin/install/fetch_latest_version");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

function bytes(n: number, seed: number): Buffer {
  const b = Buffer.alloc(n);
  let s = seed >>> 0;
  for (let i = 0; i < n; i++) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    b[i] = s >>> 24;
  }
  return b;
}

/** What the server answers for a path: the head, then the body's pieces; `cut`: the connection closes after them. */
type Answer = { head: string; pieces: Buffer[]; cut?: boolean };
const body = bytes(7000, 1);
const answers: Record<string, Answer> = {
  "/ok/Dolphin.zip": {
    head: "HTTP/1.1 200 OK\r\nContent-Length: 7000\r\nConnection: close\r\n\r\n",
    pieces: [body.subarray(0, 1000), body.subarray(1000, 5000), body.subarray(5000)],
  },
  "/chunked/Dolphin.zip": {
    head: "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
    pieces: [
      Buffer.concat([Buffer.from("3e8\r\n"), body.subarray(0, 1000), Buffer.from("\r\n")]),
      Buffer.concat([Buffer.from("7d0\r\n"), body.subarray(1000, 3000), Buffer.from("\r\n0\r\n\r\n")]),
    ],
  },
  "/closed/Dolphin.zip": {
    head: "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n",
    pieces: [body.subarray(0, 1000), body.subarray(1000, 2500)],
  },
  "/files/Dolphin%20Build%C3%A9.zip": {
    head: "HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n",
    pieces: [body.subarray(0, 10)],
  },
  "/missing.zip": {
    head: "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\n",
    pieces: [Buffer.from("nope")],
  },
  "/broken.zip": {
    head: "HTTP/1.1 500 Broken Thing\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    pieces: [],
  },
  "/cut.zip": {
    head: "HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n",
    pieces: [body.subarray(0, 1000)],
    cut: true,
  },
  "/empty.zip": { head: "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", pieces: [] },
};

const requests: string[][] = [];
const server = net.createServer((socket) => {
  let got = "";
  socket.on("data", async (chunk) => {
    got += chunk.toString("latin1");
    const end = got.indexOf("\r\n\r\n");
    if (end === -1 || got.startsWith("DONE")) {
      return;
    }
    const lines = got.slice(0, end).split("\r\n");
    got = "DONE";
    requests.push(lines);
    const target = lines[0].split(" ")[1];
    const answer = answers[target.split("?")[0]] ?? answers["/missing.zip"];
    socket.write(answer.head);
    for (const piece of answer.pieces) {
      await new Promise((resolve) => setTimeout(resolve, 150));
      socket.write(piece);
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
    if (answer.cut) {
      socket.destroy();
    } else {
      socket.end();
    }
  });
  socket.on("error", () => undefined);
});

async function main() {
  // A fixed port, not one the system picks: on this machine some of the ports it picks (30000s) are
  // ones a connect to times out on.
  for (let port = 18765; ; port++) {
    const ok = await new Promise<boolean>((resolve) => {
      server.once("error", () => resolve(false));
      server.listen(port, "127.0.0.1", () => resolve(true));
    });
    if (ok) {
      break;
    }
  }
  const port = (server.address() as net.AddressInfo).port;
  const masked = (text: string) => text.split(scratch).join("<root>").split(String(port)).join("<port>");
  const base = `http://127.0.0.1:${port}`;

  const steps: unknown[] = [];
  const dest = path.join(scratch, "downloads", "Ünï côdé");
  fs.mkdirSync(dest, { recursive: true });
  fs.writeFileSync(path.join(dest, "Dolphin.zip"), "an older file, written over");
  const downloads: [string, string][] = [
    ["whole, with a length", `${base}/ok/Dolphin.zip`],
    ["chunked, no length", `${base}/chunked/Dolphin.zip?x=1#frag`],
    ["no length, ends at the close", `${base}/closed/Dolphin.zip`],
    ["escaped name", `${base}/files/Dolphin%20Build%C3%A9.zip`],
    ["not found", `${base}/missing.zip`],
    ["server error", `${base}/broken.zip`],
    ["cut short", `${base}/cut.zip`],
    ["empty", `${base}/empty.zip`],
    ["not a URL", "not a url"],
    ["nothing listening", "http://127.0.0.1:9/x.zip"],
  ];
  for (const [name, url] of downloads) {
    logLines.length = 0;
    requests.length = 0;
    const progress: number[][] = [];
    const s: Record<string, unknown> = { name, url: masked(url) };
    try {
      s.result = masked(await downloadLatestDolphin(url, dest, (c: number, t: number) => progress.push([c, t])));
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      s.error = { class: e.constructor.name, message: masked(e.message), code: e.code ?? null };
    }
    s.progress = progress;
    s.logs = logLines.map(masked);
    s.requests = requests.map((r) => r.map(masked));
    s.files = fs
      .readdirSync(dest)
      .sort()
      .map((f) => {
        const data = fs.readFileSync(path.join(dest, f));
        return { name: f, size: data.length, sha256: sha256(data) };
      });
    steps.push(s);
  }
  server.close();

  // execute_command: Node, which prints what it was given.
  const node = "node";
  const script = (code: string) => ["-e", code];
  const commands: [string, string, string[], Record<string, string> | null][] = [
    ["stdout", node, script("process.stdout.write(JSON.stringify(process.argv.slice(1)))"), null],
    [
      "quoting",
      node,
      [
        ...script("process.stdout.write(JSON.stringify(process.argv.slice(1)))"),
        "a b",
        'say "hi"',
        "back\\slash\\",
        'tail\\"',
        "",
        "ünï côdé",
        "%PATH%",
        "a&b|c",
      ],
      null,
    ],
    ["stderr only", node, script("process.stderr.write('  version 1.2.3\\n')"), null],
    ["both", node, script("process.stdout.write(' out ');process.stderr.write('err')"), null],
    ["exit 3, nothing printed", node, script("process.exit(3)"), null],
    ["exit 3, stderr", node, script("process.stderr.write('bad\\n');process.exit(3)"), null],
    [
      "exit 4, stdout blank",
      node,
      script("process.stdout.write('   \\n');process.stderr.write('  \\n');process.exit(4)"),
      null,
    ],
    ["text in pieces", node, script("process.stdout.write('é'.repeat(70000))"), null],
    [
      "environment",
      node,
      script("process.stdout.write(JSON.stringify([process.env.PPO_GOLDEN, process.env.PPO_OTHER ?? null]))"),
      { PPO_GOLDEN: "ünï=côdé", PATH: process.env.PATH ?? "", SystemRoot: process.env.SystemRoot ?? "" },
    ],
    ["no such program", "ppo-no-such-program", ["x"], null],
    ["no such program, path", path.join(scratch, "none", "x.exe"), [], null],
  ];
  process.env.PPO_OTHER = "the launcher's";
  for (const [name, command, args, env] of commands) {
    const s: Record<string, unknown> = { name, command: masked(command), args, env };
    try {
      const out: string = await executeCommand(command, args, env ? { env } : undefined);
      s.result = out.length > 200 ? { length: out.length, sha256: sha256(Buffer.from(out)) } : out;
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      s.error = { class: e.constructor.name, message: masked(e.message), code: e.code ?? null };
    }
    steps.push(s);
  }

  for (const type of ["netplay", "playback"]) {
    for (const beta of [false, true, null]) {
      logLines.length = 0;
      const result = beta === null ? await fetchLatestVersion(type) : await fetchLatestVersion(type, beta);
      steps.push({ name: `fetchLatestVersion ${type} ${beta}`, type, beta, result, logs: [...logLines] });
    }
  }
  process.stdout.write(JSON.stringify({ steps }, null, 1) + "\n");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
