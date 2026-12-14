/**
 * What the original's decodeWav (wav.ts) does with a file whose `fmt ` chunk names 0 channels: `len / 0` frames.
 * Each file is decoded in a worker thread, which is given 3 seconds to answer; one that has not answered by then is
 * written down as such and stopped.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/wav_no_channels.golden.ts > src-tauri/crates/brawl_assets/tests/golden/wav_no_channels.json
 */
import path from "path";
import { Worker } from "worker_threads";

import { emit } from "./lib";

const WAIT_MS = 3000;
const wavTs = path.resolve(__dirname, "../../../../../src/brawl_assets/wav.ts");

/** A PCM WAV file of 0 channels at 32000 Hz, 16 bits, whose data chunk is `dataLen` bytes of 0x11. */
function noChannels(dataLen: number): Buffer {
  const b = Buffer.alloc(44 + dataLen, 0x11);
  b.write("RIFF", 0, "latin1");
  b.writeUInt32LE(36 + dataLen, 4);
  b.write("WAVE", 8, "latin1");
  b.write("fmt ", 12, "latin1");
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(0, 22);
  b.writeUInt32LE(32000, 24);
  b.writeUInt32LE(0, 28);
  b.writeUInt16LE(0, 32);
  b.writeUInt16LE(16, 34);
  b.write("data", 36, "latin1");
  b.writeUInt32LE(dataLen, 40);
  return b;
}

const code = `
const { parentPort, workerData } = require("worker_threads");
const { decodeWav } = require(workerData.wavTs);
parentPort.postMessage({ started: true });
let out;
try {
  const w = decodeWav(Buffer.from(workerData.hex, "hex"));
  out = { ok: { sampleRate: w.sampleRate, channels: w.channels.map((c) => Array.from(c)) } };
} catch (e) {
  out = { error: e.message };
}
parentPort.postMessage({ out });
`;

function decodeInWorker(hex: string): Promise<unknown> {
  return new Promise((resolve, reject) => {
    const worker = new Worker(code, { eval: true, workerData: { wavTs, hex } });
    let timer: NodeJS.Timeout | null = null;
    worker.on("message", (m: { started?: boolean; out?: unknown }) => {
      if (m.started) {
        timer = setTimeout(() => {
          worker.terminate().then(() => resolve({ noAnswerAfterMs: WAIT_MS }), reject);
        }, WAIT_MS);
      } else {
        if (timer) {
          clearTimeout(timer);
        }
        worker.terminate().then(() => resolve(m.out), reject);
      }
    });
    worker.on("error", reject);
  });
}

async function main() {
  const cases: unknown[] = [];
  for (const dataLen of [0, 1, 1000]) {
    const hex = noChannels(dataLen).toString("hex");
    cases.push({ fn: "decodeWavNoChannels", hex, out: await decodeInWorker(hex) });
  }
  emit(cases);
}

main().catch((e) => {
  // eslint-disable-next-line no-console
  console.error(e);
  process.exit(1);
});
