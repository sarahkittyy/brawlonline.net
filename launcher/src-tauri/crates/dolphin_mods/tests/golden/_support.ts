/* eslint-disable */
// What this crate's golden scripts share. Each script is run from launcher/ as
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/<name>.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/<name>.json
// (PORTING.md, "Golden files"). Import this first: it stands in for Electron's `app` (the scripts
// run under Electron as Node, where there is none) and keeps electron-log off stdout.
const Module = require("module");

// (Exported: a script whose subject asks more of Electron adds it here, before it calls the subject.)
export const electronStub: Record<string, unknown> = {
  app: {
    getPath: (name: string) => `C:\\golden\\${name}`,
    getName: () => "Brawl Online-golden",
    getVersion: () => "0.0.0",
    isPackaged: false,
  },
};
const realLoad = Module._load;
Module._load = function (request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return electronStub;
  }
  return realLoad.call(this, request, ...rest);
};

const electronLog = require("electron-log");
for (const transport of Object.values(electronLog.transports ?? {}) as { level?: unknown }[]) {
  if (transport) {
    transport.level = false;
  }
}
// electron-log's default export is the same object under ts-node's interop.
if (electronLog.default?.transports) {
  for (const transport of Object.values(electronLog.default.transports) as { level?: unknown }[]) {
    if (transport) {
      transport.level = false;
    }
  }
}

/** A seeded generator (mulberry32): the same inputs every run. */
export function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function pick<T>(random: () => number, items: readonly T[]): T {
  return items[Math.floor(random() * items.length)];
}

/** Prints the golden file. NaN and the infinities are written as strings ("NaN", "Infinity", "-Infinity"). */
export function emit(value: unknown): void {
  process.stdout.write(
    JSON.stringify(
      value,
      (_key, v) => (typeof v === "number" && !Number.isFinite(v) ? String(v) : v === undefined ? null : v),
      1,
    ) + "\n",
  );
}
