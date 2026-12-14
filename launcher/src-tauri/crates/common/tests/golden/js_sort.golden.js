/* eslint-disable */
// Array.prototype.sort with a comparator that is no order (NaN differences, which V8 takes as 0),
// for arrays of 2 to 600 items: the order V8's TimSort leaves, how often it called the comparator
// and a hash of the pairs it called it with, in their order. Run with the launcher's Electron as
// Node (its V8 is the launcher's), from launcher/:
//   ELECTRON_RUN_AS_NODE=1 node_modules/electron/dist/electron.exe src-tauri/crates/common/tests/golden/js_sort.golden.js | gzip -n -9 > src-tauri/crates/common/tests/golden/js_sort.json.gz
// The Rust test is tests/js_sort.rs.

// mulberry32, from a fixed seed.
let seed = 4242;
const random = () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const int = (from, to) => from + Math.floor(random() * (to - from + 1));
const pick = (list) => list[Math.floor(random() * list.length)];

// The values of one array: runs up and down (V8 finds and gallops them), repeats, NaN at a rate.
function values(n, nanRate, shape) {
  const out = [];
  let v = int(0, 50);
  for (let i = 0; i < n; i++) {
    if (shape === "random") {
      v = int(0, n);
    } else if (shape === "few") {
      v = int(0, 4);
    } else if (shape === "runs") {
      if (random() < 0.08) {
        v = int(0, n);
      } else {
        v += random() < 0.85 ? int(0, 3) : -int(1, 3);
      }
    } else if (shape === "down") {
      v -= int(0, 2);
    } else {
      // Two sorted halves, as the samples of two tracks are.
      v = i < n / 2 ? i * 2 : (i - Math.floor(n / 2)) * 2 + 1;
    }
    out.push(random() < nanRate ? NaN : v);
  }
  return out;
}

const cases = [];
const shapes = ["random", "few", "runs", "down", "halves"];
for (let n = 2; n <= 600; n++) {
  const kind = n % 2 === 0 ? "difference" : "mp4";
  const nanRate = pick([0, 0.02, 0.1, 0.3, 0.7, 1]);
  const shape = pick(shapes);
  const times = values(n, nanRate, shape);
  const tracks = times.map(() => int(0, 2));
  const items = times.map((time, i) => ({ i, time, track: tracks[i] }));
  let calls = 0;
  let hash = 0x811c9dc5;
  const mix = (x) => {
    hash = Math.imul(hash ^ x, 0x01000193) >>> 0;
  };
  items.sort((a, b) => {
    calls++;
    mix(a.i);
    mix(b.i);
    // mp4_concat.ts's comparison, and a plain difference.
    return kind === "mp4" ? a.time - b.time || a.track - b.track : a.time - b.time;
  });
  cases.push({
    kind,
    times: times.map((t) => (Number.isNaN(t) ? null : t)),
    tracks: kind === "mp4" ? tracks : undefined,
    order: items.map((x) => x.i),
    calls,
    hash,
  });
}
process.stdout.write(`{"version":${JSON.stringify(process.versions.v8)},"cases":[\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]}\n`);
