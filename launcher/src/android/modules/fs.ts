// fs.ts - the `fs` / `fs/promises` calls the main-process modules run in the page make (ANDROID.md: accounts'
// sessions, social's chat history and shared files, spectate's live game file), as synchronous requests to the app
// (LauncherBridge's android:fs, LauncherFiles.java), inside the app's own folders. Binary data travels as base64.
import { Buffer } from "buffer";

type FsAnswer = { ok: boolean; data?: any; error?: string; code?: string };

function fsCall(op: string, args: Record<string, unknown>): FsAnswer {
  const bridge = window.AndroidLauncherBridge;
  if (!bridge) throw new Error("AndroidLauncherBridge is missing");
  const answer: FsAnswer = JSON.parse(bridge.sendSync("android:fs", JSON.stringify({ op, ...args })) || "null") || {
    ok: false,
    error: "no answer",
  };
  if (!answer.ok) {
    const err: any = new Error(`${answer.code || "EIO"}: ${answer.error || `${op} failed`}`);
    err.code = answer.code;
    throw err;
  }
  return answer;
}

function encodingOf(options: unknown): string | undefined {
  if (typeof options === "string") return options;
  if (options && typeof options === "object" && "encoding" in options) return (options as any).encoding ?? undefined;
  return undefined;
}

function payload(data: unknown): { data?: string; dataBase64?: string } {
  if (typeof data === "string") return { data };
  if (data instanceof Uint8Array) return { dataBase64: Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString("base64") };
  if (data instanceof ArrayBuffer) return { dataBase64: Buffer.from(data).toString("base64") };
  return { data: String(data) };
}

export function readFileSync(path: string, options?: unknown): any {
  const enc = encodingOf(options);
  const answer = fsCall("read", { path, binary: !enc });
  return enc ? (answer.data ?? "") : Buffer.from(answer.data ?? "", "base64");
}
export function writeFileSync(path: string, data: unknown, _options?: unknown): void {
  fsCall("write", { path, ...payload(data) });
}
export function appendFileSync(path: string, data: unknown, _options?: unknown): void {
  fsCall("append", { path, ...payload(data) });
}
export function existsSync(path: string): boolean {
  try {
    return fsCall("exists", { path }).data === "true";
  } catch {
    return false;
  }
}
export function mkdirSync(path: string, _options?: unknown): void {
  fsCall("mkdir", { path });
}
export function renameSync(from: string, to: string): void {
  fsCall("rename", { path: from, to });
}
export function unlinkSync(path: string): void {
  fsCall("delete", { path });
}
export function rmSync(path: string, options?: { recursive?: boolean; force?: boolean }): void {
  try {
    fsCall("rm", { path, recursive: !!options?.recursive });
  } catch (err: any) {
    if (!(options?.force && err?.code === "ENOENT")) throw err;
  }
}
export function rmdirSync(path: string): void {
  fsCall("rmdir", { path });
}
export function readdirSync(path: string): string[] {
  return fsCall("readdir", { path }).data as string[];
}
export function linkSync(from: string, to: string): void {
  fsCall("link", { path: from, to });
}
export function statSync(path: string) {
  const s = fsCall("stat", { path }).data as { size: number; mtimeMs: number; file: boolean; dir: boolean };
  return {
    size: s.size,
    mtimeMs: s.mtimeMs,
    mtime: new Date(s.mtimeMs),
    birthtime: new Date(s.mtimeMs),
    birthtimeMs: s.mtimeMs,
    isFile: () => s.file,
    isDirectory: () => s.dir,
  };
}
export function mkdtempSync(prefix: string): string {
  return fsCall("mkdtemp", { path: prefix }).data as string;
}

/** fs/promises' FileHandle, for files written in order (spectate's live game file, social's exclusive create). */
export class FileHandle {
  constructor(readonly fd: number) {}
  async write(data: unknown) {
    fsCall("hwrite", { path: "", handle: this.fd, ...payload(data) });
    return { bytesWritten: typeof data === "string" ? data.length : (data as Uint8Array).byteLength };
  }
  async writeFile(data: unknown) {
    await this.write(data);
  }
  /** Reads `length` bytes at `position` (or where the last read ended) into `buffer` at `offset`. */
  async read(buffer: Uint8Array, offset = 0, length = buffer.byteLength - offset, position: number | null = null) {
    const data = Buffer.from(
      fsCall("hread", { path: "", handle: this.fd, length, position: position ?? -1 }).data as string,
      "base64",
    );
    buffer.set(data, offset);
    return { bytesRead: data.byteLength, buffer };
  }
  async stat() {
    const s = fsCall("hstat", { path: "", handle: this.fd }).data as { size: number; mtimeMs: number };
    return { size: s.size, mtimeMs: s.mtimeMs, mtime: new Date(s.mtimeMs), birthtime: new Date(s.mtimeMs), isFile: () => true, isDirectory: () => false };
  }
  async sync() {}
  async datasync() {}
  async close() {
    fsCall("hclose", { path: "", handle: this.fd });
  }
}
export function openSync(path: string, flags = "r"): number {
  return fsCall("open", { path, flags }).data as number;
}

export const promises = {
  readFile: async (path: string, options?: unknown) => readFileSync(path, options),
  writeFile: async (path: string, data: unknown, options?: unknown) => writeFileSync(path, data, options),
  appendFile: async (path: string, data: unknown, options?: unknown) => appendFileSync(path, data, options),
  mkdir: async (path: string, options?: unknown) => mkdirSync(path, options),
  rename: async (from: string, to: string) => renameSync(from, to),
  unlink: async (path: string) => unlinkSync(path),
  rm: async (path: string, options?: { recursive?: boolean; force?: boolean }) => rmSync(path, options),
  rmdir: async (path: string) => rmdirSync(path),
  readdir: async (path: string) => readdirSync(path),
  link: async (from: string, to: string) => linkSync(from, to),
  stat: async (path: string) => statSync(path),
  lstat: async (path: string) => statSync(path),
  chmod: async (_path: string, _mode: number) => undefined,
  mkdtemp: async (prefix: string) => mkdtempSync(prefix),
  access: async (path: string) => {
    if (!existsSync(path)) {
      const err: any = new Error(`ENOENT: ${path}`);
      err.code = "ENOENT";
      throw err;
    }
  },
  open: async (path: string, flags = "r", _mode?: number) => new FileHandle(openSync(path, flags)),
};

export const {
  readFile,
  writeFile,
  appendFile,
  mkdir,
  rename,
  unlink,
  rm,
  rmdir,
  readdir,
  link,
  stat,
  lstat,
  chmod,
  mkdtemp,
  access,
  open,
} = promises;

export default {
  readFileSync,
  writeFileSync,
  appendFileSync,
  existsSync,
  mkdirSync,
  renameSync,
  unlinkSync,
  rmSync,
  rmdirSync,
  readdirSync,
  linkSync,
  statSync,
  mkdtempSync,
  openSync,
  promises,
};
