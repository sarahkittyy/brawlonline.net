// node_shims.ts - browser stand-ins for the Node modules the launcher's preload and shared code import, for the
// Android WebView bundle (ANDROID.md; aliased in .erb/configs/webpack.config.android.ts). Only what that code uses.

import { sha1 } from "@noble/hashes/legacy.js";
import { bytesToHex, utf8ToBytes } from "@noble/hashes/utils.js";

// --- path (POSIX: Android paths) ---------------------------------------------------------------------------------
function normalizeParts(parts: string[]): string[] {
  const out: string[] = [];
  for (const part of parts) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (out.length && out[out.length - 1] !== "..") out.pop();
      else out.push("..");
    } else {
      out.push(part);
    }
  }
  return out;
}
function isAbsolute(p: string): boolean {
  return p.startsWith("/");
}
function normalize(p: string): string {
  const abs = isAbsolute(p);
  const joined = normalizeParts(p.split("/")).join("/");
  return (abs ? "/" : "") + joined || (abs ? "/" : ".");
}
function join(...parts: string[]): string {
  return normalize(parts.filter(Boolean).join("/"));
}
function resolve(...parts: string[]): string {
  let out = "";
  for (const part of parts) out = isAbsolute(part) ? part : out ? `${out}/${part}` : part;
  return normalize(isAbsolute(out) ? out : `/${out}`);
}
function relative(from: string, to: string): string {
  const a = normalizeParts(resolve(from).split("/"));
  const b = normalizeParts(resolve(to).split("/"));
  let i = 0;
  while (i < a.length && i < b.length && a[i] === b[i]) i++;
  return [...a.slice(i).map(() => ".."), ...b.slice(i)].join("/");
}
function basename(p: string, ext?: string): string {
  const base = p.replace(/\/+$/, "").split("/").pop() ?? "";
  return ext && base.endsWith(ext) ? base.slice(0, -ext.length) : base;
}
function dirname(p: string): string {
  const parts = p.replace(/\/+$/, "").split("/");
  parts.pop();
  return parts.join("/") || (isAbsolute(p) ? "/" : ".");
}
function extname(p: string): string {
  const base = basename(p);
  const dot = base.lastIndexOf(".");
  return dot > 0 ? base.slice(dot) : "";
}
export const path = { join, resolve, relative, isAbsolute, normalize, basename, dirname, extname, sep: "/", delimiter: ":" };

// --- crypto (src/utils/ipc.ts hashes payloads with sha1) ---------------------------------------------------------
export const crypto = {
  randomUUID(): string {
    return globalThis.crypto.randomUUID();
  },
  randomBytes(n: number): Uint8Array {
    return globalThis.crypto.getRandomValues(new Uint8Array(n));
  },
  createHash(algorithm: string) {
    if (algorithm !== "sha1") throw new Error(`crypto shim: ${algorithm} is not available`);
    let data = "";
    return {
      update(value: string) {
        data += value;
        return this;
      },
      digest(encoding: string) {
        if (encoding !== "hex") throw new Error(`crypto shim: digest ${encoding}`);
        return bytesToHex(sha1(utf8ToBytes(data)));
      },
    };
  },
};

// --- electron-log (to the WebView console, which the app forwards to logcat) --------------------------------------
type Logger = Record<"error" | "warn" | "info" | "verbose" | "debug" | "silly" | "log", (...args: any[]) => void> & {
  scope(name: string): Logger;
};
function makeLogger(scopeName?: string): Logger {
  const prefix = scopeName ? `[${scopeName}]` : "";
  const at = (fn: (...args: any[]) => void) => (...args: any[]) => (prefix ? fn(prefix, ...args) : fn(...args));
  return {
    error: at(console.error),
    warn: at(console.warn),
    info: at(console.info),
    verbose: at(console.debug),
    debug: at(console.debug),
    silly: at(console.debug),
    log: at(console.log),
    scope: (name: string) => makeLogger(name),
  };
}
export const electronLog = Object.assign(makeLogger(), {
  transports: { file: { level: false }, console: { level: "info" }, ipc: { level: false } },
  initialize() {},
  errorHandler: { startCatching() {} },
});

// --- fs-extra (the preload's utils.pathExists): asks the app ---------------------------------------------------------
export const fsExtra = {
  async pathExists(p: string): Promise<boolean> {
    const bridge = (window as any).AndroidLauncherBridge;
    return bridge ? JSON.parse(bridge.sendSync("android:pathExists", JSON.stringify({ path: p })) || "false") : false;
  },
};
