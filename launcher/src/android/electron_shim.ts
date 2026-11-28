// electron_shim.ts - what the launcher's preload and renderer use of Electron, for the Android app's WebView
// (ANDROID.md). Aliased as `electron` in the Android bundle (.erb/configs/webpack.config.android.ts).
//
// The app gives the page a JavaScript interface, `AndroidLauncherBridge` (EmissaryRecomp's LauncherBridge.java):
//   invoke(callId, name, payloadJson)  an IPC main endpoint (src/utils/ipc.ts); answered later through
//                                      window.__androidBridge.resolve(callId, resultJson) or .reject(callId, message)
//   send(name, payloadJson)            a one-way message (ipcRenderer.send)
//   sendSync(name, payloadJson)        a synchronous one (the preload's bootstrap): returns the JSON answer
//   shell(action, argument)            shell.openExternal / openPath / showItemInFolder
// and calls window.__androidBridge.emit(name, payloadJson) for a main-to-renderer event (webContents.send).

import { androidDefaultSettings, mergeSettings } from "./default_settings";

type Listener = (event: unknown, ...args: any[]) => void;

type NativeBridge = {
  invoke(callId: number, name: string, payloadJson: string): void;
  send(name: string, payloadJson: string): void;
  sendSync(name: string, payloadJson: string): string;
  shell(action: string, argument: string): void;
};

declare global {
  interface Window {
    AndroidLauncherBridge?: NativeBridge;
    __androidBridge?: {
      resolve(callId: number, resultJson: string): void;
      reject(callId: number, message: string): void;
      emit(name: string, payloadJson: string): void;
    };
  }
}

const pending = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
const listeners = new Map<string, Set<Listener>>();
let nextCallId = 1;

function native(): NativeBridge {
  const bridge = window.AndroidLauncherBridge;
  if (!bridge) {
    throw new Error("AndroidLauncherBridge is missing: the launcher runs only inside the Android app");
  }
  return bridge;
}

// `undefined` survives the trip as the string "__undefined" (src/utils/ipc.ts does the same for payload hashes).
function encode(value: unknown): string {
  return JSON.stringify(value === undefined ? null : value, (_, v) => (v === undefined ? "__undefined" : v));
}
function decode(json: string): any {
  if (!json) return undefined;
  return JSON.parse(json, (_, v) => (v === "__undefined" ? undefined : v));
}

window.__androidBridge = {
  resolve(callId, resultJson) {
    const call = pending.get(callId);
    if (!call) return;
    pending.delete(callId);
    call.resolve(decode(resultJson));
  },
  reject(callId, message) {
    const call = pending.get(callId);
    if (!call) return;
    pending.delete(callId);
    call.reject(new Error(message));
  },
  emit(name, payloadJson) {
    const set = listeners.get(name);
    if (!set) return;
    const payload = decode(payloadJson);
    for (const listener of Array.from(set)) {
      try {
        listener({ sender: null }, payload);
      } catch (err) {
        console.error(`[android] listener for ${name} threw`, err);
      }
    }
  },
};

// Main-process modules running in the page (src/android/main.ts; utils/ipc.ts registers their handlers here).
const localHandlers = new Map<string, (event: unknown, payload: any) => Promise<any>>();

/** A request to one of the app's own endpoints (LauncherBridge): its result. */
export function callApp(name: string, payload: unknown): Promise<any> {
  const callId = nextCallId++;
  return new Promise<any>((resolve, reject) => {
    pending.set(callId, { resolve, reject });
    try {
      native().invoke(callId, name, encode(payload));
    } catch (err) {
      pending.delete(callId);
      reject(err);
    }
  }).then((response) => response?.result);
}

export const ipcRenderer = {
  emitLocal(name: string, payload: unknown) {
    window.__androidBridge!.emit(name, encode(payload));
  },
  invoke(name: string, ...args: any[]): Promise<any> {
    const local = localHandlers.get(name);
    if (local) return local(null, args.length <= 1 ? args[0] : args);
    const callId = nextCallId++;
    return new Promise((resolve, reject) => {
      pending.set(callId, { resolve, reject });
      try {
        native().invoke(callId, name, encode(args.length <= 1 ? args[0] : args));
      } catch (err) {
        pending.delete(callId);
        reject(err);
      }
    });
  },
  send(name: string, ...args: any[]): void {
    native().send(name, encode(args.length <= 1 ? args[0] : args));
  },
  sendSync(name: string, ...args: any[]): any {
    const answer = decode(native().sendSync(name, encode(args.length <= 1 ? args[0] : args)));
    if (name === "getAppSettingsSync") {
      // The app keeps the changed settings; the defaults are the desktop's, with the phone's folders.
      const paths = decode(native().sendSync("android:paths", "null")) || {};
      return mergeSettings(androidDefaultSettings({ replays: paths.replays || "", disc: paths.disc }), answer);
    }
    return answer;
  },
  on(name: string, listener: Listener) {
    if (!listeners.has(name)) listeners.set(name, new Set());
    listeners.get(name)!.add(listener);
    return ipcRenderer;
  },
  once(name: string, listener: Listener) {
    const wrapped: Listener = (event, ...args) => {
      ipcRenderer.removeListener(name, wrapped);
      listener(event, ...args);
    };
    return ipcRenderer.on(name, wrapped);
  },
  removeListener(name: string, listener: Listener) {
    listeners.get(name)?.delete(listener);
    return ipcRenderer;
  },
  removeAllListeners(name?: string) {
    if (name) listeners.delete(name);
    else listeners.clear();
    return ipcRenderer;
  },
};

export const contextBridge = {
  exposeInMainWorld(key: string, api: unknown) {
    (window as any)[key] = api;
  },
};

export const shell = {
  async openExternal(url: string) {
    native().shell("openExternal", url);
  },
  async openPath(path: string) {
    native().shell("openPath", path);
    return "";
  },
  showItemInFolder(path: string) {
    native().shell("showItemInFolder", path);
  },
};

export const webUtils = {
  // A File from a picker or a drop has no path in a WebView.
  getPathForFile(_: File): string {
    return "";
  },
};

// Main-process names the shared modules import (src/utils/ipc.ts); never used in the renderer.
export const ipcMain = {
  handle(name: string, handler: (event: unknown, payload: any) => Promise<any>) {
    localHandlers.set(name, handler);
  },
  removeHandler(name: string) {
    localHandlers.delete(name);
  },
  on() {},
};

// --- electron.app / safeStorage for main-process modules in the page ------------------------------------------------
let appPaths: Record<string, string> | null = null;
function paths(): Record<string, string> {
  if (!appPaths) appPaths = decode(native().sendSync("android:paths", "null")) || {};
  return appPaths!;
}
export const app = {
  isPackaged: true,
  getPath(name: string): string {
    const p = paths();
    // userData: the launcher's own files (sessions.json, ...); the rest under the app's data folder.
    return name === "userData" ? p.launcher : name === "temp" ? p.cache : p.data;
  },
  getVersion: () => (window as any).electron?.bootstrap?.appVersion ?? "android",
  getName: () => "Brawl Online",
  getLocale: () => navigator.language,
  getAppPath: () => "/",
  on() {},
  whenReady: () => Promise.resolve(),
};
export const safeStorage = {
  isEncryptionAvailable: () => false,
  encryptString: (s: string) => s,
  decryptString: (s: string) => s,
};

// --- fetch: the accounts server has no CORS headers, so its requests go through the app ------------------------------
// The app answers the status and headers, then sends the body as `__androidStream` events as it reads it (the social
// and spectate streams are long-lived answers read as they come); events for an answer not yet here wait for it.
type StreamEvent = { id: number; chunk?: string; end?: boolean; error?: string };
const streamSinks = new Map<number, (e: StreamEvent) => void>();
const streamEarly = new Map<number, StreamEvent[]>();
ipcRenderer.on("__androidStream", (_event: unknown, e: StreamEvent) => {
  const sink = streamSinks.get(e.id);
  if (sink) sink(e);
  else streamEarly.set(e.id, [...(streamEarly.get(e.id) || []), e]);
});

const pageFetch = window.fetch.bind(window);
const APP_HOSTS = /^https:\/\/([a-z0-9-]+\.)*brawlonline\.net(\/|$)/i;
function bytesToBase64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}
function base64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
function abortError(signal?: AbortSignal | null): unknown {
  return signal?.reason ?? new DOMException("The operation was aborted.", "AbortError");
}

window.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
  const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
  if (!APP_HOSTS.test(url)) return pageFetch(input, init);
  const signal = init?.signal ?? (input instanceof Request ? input.signal : undefined);
  if (signal?.aborted) throw abortError(signal);
  const headers: Record<string, string> = {};
  new Headers(init?.headers || (input instanceof Request ? input.headers : undefined)).forEach((v, k) => {
    headers[k] = v;
  });
  const request: Record<string, unknown> = { url, method: init?.method || "GET", headers };
  const b = init?.body;
  if (typeof b === "string") request.body = b;
  else if (b instanceof URLSearchParams) request.body = b.toString();
  else if (b instanceof Uint8Array) request.bodyBase64 = bytesToBase64(b);
  else if (b instanceof ArrayBuffer) request.bodyBase64 = bytesToBase64(new Uint8Array(b));
  else if (b instanceof Blob) request.bodyBase64 = bytesToBase64(new Uint8Array(await b.arrayBuffer()));

  const pending = callApp("android:httpStream", request);
  const res: { id: number; status: number; headers: Record<string, string> } = await (signal
    ? Promise.race([
        pending,
        new Promise<never>((_, reject) => signal.addEventListener("abort", () => reject(abortError(signal)), { once: true })),
      ]).catch((err) => {
        // Aborted while waiting: the answer, when it comes, is closed.
        pending.then((r) => r && callApp("android:httpAbort", { id: r.id })).catch(() => undefined);
        throw err;
      })
    : pending);

  const id = res.id;
  let controller!: ReadableStreamDefaultController<Uint8Array>;
  let done = false;
  const finish = () => {
    done = true;
    streamSinks.delete(id);
  };
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      controller = c;
    },
    cancel() {
      if (!done) {
        finish();
        void callApp("android:httpAbort", { id }).catch(() => undefined);
      }
    },
  });
  const sink = (e: StreamEvent) => {
    if (done) return;
    if (e.chunk) controller.enqueue(base64ToBytes(e.chunk));
    if (e.error !== undefined) {
      finish();
      controller.error(new TypeError(`network error: ${e.error}`));
    } else if (e.end) {
      finish();
      controller.close();
    }
  };
  streamSinks.set(id, sink);
  for (const e of streamEarly.get(id) || []) sink(e);
  streamEarly.delete(id);
  signal?.addEventListener(
    "abort",
    () => {
      if (done) return;
      finish();
      controller.error(abortError(signal));
      void callApp("android:httpAbort", { id }).catch(() => undefined);
    },
    { once: true },
  );
  const nullBody = res.status === 204 || res.status === 304 || init?.method === "HEAD";
  if (nullBody) {
    // No body to hand over; the stream's end event still comes and clears the sink.
    return new Response(null, { status: res.status, headers: res.headers || {} });
  }
  return new Response(body, { status: res.status, headers: res.headers || {} });
};
export const BrowserWindow = {
  getAllWindows: () => [] as any[],
};

export default { ipcRenderer, contextBridge, shell, webUtils, ipcMain, BrowserWindow, app, safeStorage };

// For tests (EmissaryRecomp's tools/android/launcher_eval.mjs): the page's requests to the app and its IPC.
(window as any).__androidLauncher = { callApp, ipcRenderer };
