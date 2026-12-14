/**
 * utils/copy_file.ts, for src/copy_file.rs: hashFileWithProgress's digests and progress reports for
 * the tests' pseudo-random bytes, throttleProgress's choices, and what a copy of a read-only file is.
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/copy_file.golden.ts > src-tauri/crates/common/tests/golden/copy_file.json
 */
import fs from "fs";
import os from "os";
import path from "path";

import { copyFileWithProgress, hashFileWithProgress, throttleProgress } from "../../../../../src/utils/copy_file";
import { printGolden, seededRandom } from "./_lines";

function data(size: number, seed = 1): Buffer {
  const b = Buffer.alloc(size);
  let x = seed;
  for (let i = 0; i < size; i++) {
    x = (x * 1103515245 + 12345) >>> 0;
    b[i] = x >>> 24;
  }
  return b;
}

const random = seededRandom(0xc0b1);

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "copy-file-golden-"));
  try {
    const hash: unknown[] = [];
    const sizes: [number, number, number][] = [
      [100_003, 1, 10_000],
      [0, 1, 1000],
      [1, 1, 1000],
      [999, 2, 1000],
      [1000, 2, 1000],
      [1001, 2, 1000],
      [65_536, 3, 65_536],
      [65_537, 3, 4096],
      [300_000, 4, 4 * 1024 * 1024],
      [5_000_000, 5, 1024 * 1024],
    ];
    for (const [size, seed, chunkSize] of sizes) {
      const file = path.join(root, `h-${size}-${seed}.bin`);
      await fs.promises.writeFile(file, data(size, seed));
      for (const algorithm of ["md5", "sha1", "sha256"]) {
        const progress: [number, number][] = [];
        const digest = await hashFileWithProgress(file, algorithm, (d, t) => progress.push([d, t]), chunkSize);
        hash.push({ size, seed, chunkSize, algorithm, digest, progress });
      }
    }

    const throttle: unknown[] = [];
    for (let i = 0; i < 24; i++) {
      const intervalMs = [100, 50, 250, 0][i % 4];
      const total = 1 + Math.floor(random() * 5000);
      const calls: [number, number][] = [];
      const times: number[] = [];
      let t = 1_700_000_000_000 + Math.floor(random() * 1000);
      let done = i % 3 === 0 ? 0 : Math.floor(random() * 10);
      const steps = 5 + Math.floor(random() * 40);
      for (let s = 0; s < steps && done < total; s++) {
        calls.push([done, total]);
        times.push(t);
        t += Math.floor(random() * 80);
        done += Math.floor(random() * (total / 8));
      }
      calls.push([i % 5 === 0 ? total + 3 : total, total]);
      times.push(t);
      const passed: [number, number][] = [];
      let at = 0;
      const p = throttleProgress(
        (d, tt) => passed.push([d, tt]),
        intervalMs,
        () => times[at++],
      );
      for (const [d, tt] of calls) {
        p(d, tt);
      }
      throttle.push({ intervalMs, calls, times, passed });
    }

    // A read-only source: the copy's mode (the destination is opened with the source's mode).
    const source = path.join(root, "ro.bin");
    await fs.promises.writeFile(source, data(2000, 5));
    await fs.promises.chmod(source, 0o444);
    const dest = path.join(root, "ro-copy.bin");
    const how = await copyFileWithProgress(source, dest, {
      chunkSize: 512,
      clone: async () => {
        throw new Error("cannot clone");
      },
    });
    const readOnlyCopy = [
      {
        platform: process.platform,
        how,
        sourceWritable: ((await fs.promises.stat(source)).mode & 0o200) !== 0,
        copyWritable: ((await fs.promises.stat(dest)).mode & 0o200) !== 0,
      },
    ];
    printGolden({ hash, throttle, readOnlyCopy });
  } finally {
    await fs.promises.rm(root, { recursive: true, force: true });
  }
}

main().catch((err) => {
  // eslint-disable-next-line no-console
  console.error(err);
  process.exit(1);
});
