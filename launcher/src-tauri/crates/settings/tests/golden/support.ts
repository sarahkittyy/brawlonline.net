/* eslint-disable */
/**
 * Shared by this folder's golden scripts: values in the bridge's form (src/tauri/codec.ts) as the
 * Rust tests read them, a random number generator with a seed, and Electron stood in for so that
 * src/settings loads outside the launcher.
 */
import Module from "module";
import path from "path";

const TAG = "$ppo";

/** codec.ts `encode`, with an array's holes as `undefined` and an own `__proto__` property kept. */
export function enc(value: unknown): unknown {
  if (value === undefined) {
    return { [TAG]: "undefined" };
  }
  if (typeof value === "number") {
    if (Number.isNaN(value) || value === Infinity || value === -Infinity) {
      return { [TAG]: "number", v: String(value) };
    }
    return Object.is(value, -0) ? { [TAG]: "number", v: "-0" } : value;
  }
  if (value === null || typeof value !== "object") {
    if (typeof value === "function") {
      throw new Error("a function in a golden value");
    }
    return value;
  }
  if (value instanceof Date) {
    return { [TAG]: "date", v: value.getTime() };
  }
  if (Array.isArray(value)) {
    return Array.from(value, enc);
  }
  const out: Record<string, unknown> = {};
  for (const key of Object.keys(value)) {
    Object.defineProperty(out, key, {
      value: enc((value as Record<string, unknown>)[key]),
      enumerable: true,
      writable: true,
      configurable: true,
    });
  }
  return Object.prototype.hasOwnProperty.call(out, TAG) ? { [TAG]: "object", v: out } : out;
}

/** codec.ts `decode` for what `enc` writes. */
export function dec(value: unknown): unknown {
  if (value === null || typeof value !== "object") {
    return value;
  }
  if (Array.isArray(value)) {
    return value.map(dec);
  }
  const record = value as Record<string, unknown>;
  const fields = (from: Record<string, unknown>) => {
    const out: Record<string, unknown> = {};
    for (const key of Object.keys(from)) {
      Object.defineProperty(out, key, { value: dec(from[key]), enumerable: true, writable: true, configurable: true });
    }
    return out;
  };
  switch (Object.prototype.hasOwnProperty.call(record, TAG) ? record[TAG] : undefined) {
    case "undefined":
      return undefined;
    case "number":
      return record.v === "-0" ? -0 : Number(record.v);
    case "date":
      return new Date(record.v as number);
    case "object":
      return fields(record.v as Record<string, unknown>);
    default:
      return fields(record);
  }
}

/** mulberry32: the same numbers every run. */
export function random(seed: number) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return {
    next,
    int: (n: number) => Math.floor(next() * n),
    pick: <T>(list: readonly T[]): T => list[Math.floor(next() * list.length)],
  };
}

export const launcher = process.cwd();

/** What stands in for Electron and electron-log while src/settings is loaded. */
export const fake = {
  /** `app.getPath(name)`. */
  paths: {} as Record<string, string>,
  /** Every `webContents.send(channel, payload)`. */
  sent: [] as { channel: string; payload: unknown }[],
  /** electron-log's lines, as "<level>: <text>". */
  logged: [] as string[],
};

export function standInForElectron() {
  (process as any).type = "browser";
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => fake.logged.push(`${level}: ${args.join(" ")}`);
  }
  log.scope = () => log;
  const originalLoad = (Module as any)._load;
  (Module as any)._load = function load(request: string, ...rest: unknown[]) {
    if (request === "electron") {
      return {
        app: {
          isPackaged: false,
          getPath: (name: string) => {
            if (!(name in fake.paths)) {
              throw new Error(`Failed to get '${name}' path`);
            }
            return fake.paths[name];
          },
        },
        ipcMain: { handle: () => undefined, on: () => undefined },
        BrowserWindow: {
          getAllWindows: () => [
            { webContents: { send: (channel: string, payload: unknown) => fake.sent.push({ channel, payload }) } },
          ],
        },
      };
    }
    if (request === "electron-log") {
      return { __esModule: true, default: log };
    }
    return originalLoad.call(this, request, ...rest);
  };
  return Module.createRequire(path.join(launcher, "src", "settings", "index.js"));
}
