/**
 * The page's line to the Tauri launcher's Rust side (src-tauri/app). Everything the preload script
 * did through Electron's `ipcRenderer` goes through here.
 */
import { decode, encode, wellFormed } from "../codec";

type TauriInternals = {
  invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
  transformCallback: (callback: (answer: unknown) => void, once: boolean) => number;
  unregisterCallback: (id: number) => void;
};

/**
 * `send(channel, [arg])` with `objects` (Files) alongside, which only the web view's own line can
 * carry: the Tauri call that `send` makes, written out as Tauri itself posts a call on that line.
 * Windows (WebView2); false where there is no such line.
 */
export function sendWithObjects(channel: string, args: unknown[], objects: unknown[]): boolean {
  type WebViewLine = { postMessageWithAdditionalObjects?: (message: unknown, objects: unknown[]) => void };
  const line = (window as unknown as { chrome?: { webview?: WebViewLine } }).chrome?.webview;
  if (!line?.postMessageWithAdditionalObjects) {
    return false;
  }
  const internals = tauri();
  let other = 0;
  const callback = internals.transformCallback(() => internals.unregisterCallback(other), true);
  const error = internals.transformCallback(() => internals.unregisterCallback(callback), true);
  other = error;
  line.postMessageWithAdditionalObjects(
    JSON.stringify({
      cmd: "ipc_send",
      callback,
      error,
      payload: { channel, args: args.map(encode) },
      __TAURI_INVOKE_KEY__: start.invokeKey,
    }),
    objects,
  );
  return true;
}

/** What the Rust side put in the page before any script (src-tauri/app/src/window.rs). */
export type BridgeStart = {
  /** "win32", "darwin" or "linux", as Node's process.platform. */
  platform: string;
  /** The launcher's working folder (Node's process.cwd() in Electron's preload). */
  cwd: string;
  /** Windows' per-drive working folders ("=C:" and so on), which path.resolve reads. */
  driveCwds: Record<string, string>;
  /** Where an `ipcRenderer.sendSync` asks: a URL the page fetches synchronously. */
  syncUrl: string;
  /** What Tauri wants with each call: for the one call written out by hand (electron.ts `getPathForFile`). */
  invokeKey: string;
};

const globals = window as unknown as {
  __TAURI_INTERNALS__: TauriInternals;
  __PPO_BRIDGE_START__: BridgeStart;
};

export const start: BridgeStart = globals.__PPO_BRIDGE_START__;

function tauri(): TauriInternals {
  return globals.__TAURI_INTERNALS__;
}

type InvokeAnswer = { native: boolean; value: unknown };

/** A call the Rust side answers itself (names start with "ppo:"), not one of the launcher's endpoints. */
export async function hostCall<T>(name: string, payload: unknown = {}): Promise<T> {
  const answer = (await tauri().invoke("ipc_invoke", {
    channel: name,
    payload: wellFormed(encode(payload)),
  })) as InvokeAnswer;
  return decode(answer.value) as T;
}

/** utils/ipc.ts `toJSONPreservingUndefined` + `hash`, which Electron's main process ran on each call's payload. */
async function payloadHash(payload: unknown): Promise<string> {
  const snapshot = JSON.stringify(payload || {}, (_, v) => (v === undefined ? "__undefined" : v)).replace(
    /"__undefined"/g,
    "undefined",
  );
  const digest = await crypto.subtle.digest("SHA-1", new TextEncoder().encode(snapshot));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** `ipcRenderer.invoke`: rejects with the text Electron gives a handler's failure. */
export async function invoke(channel: string, payload: unknown): Promise<unknown> {
  // Before the call, as Electron clones it: a value it cannot clone (a function, a symbol) rejects
  // with the clone's own text, not as a failure of the remote method.
  const encoded = encode(payload);
  let answer: InvokeAnswer;
  try {
    answer = (await tauri().invoke("ipc_invoke", { channel, payload: wellFormed(encoded) })) as InvokeAnswer;
  } catch (err) {
    throw new Error(`Error invoking remote method '${channel}': ${err}`);
  }
  const value = decode(answer.value);
  if (!answer.native) {
    // The old main process answered: its answer is already what Electron's handler returned.
    return value;
  }
  // utils/ipc.ts wraps every handler's answer like this. Its hash throws for a BigInt or a cycle in the
  // payload, in the main process after the handler: the call rejects as for the handler's own failure.
  let hash: string;
  try {
    hash = await payloadHash(decode(encode(payload)));
  } catch (err) {
    throw new Error(`Error invoking remote method '${channel}': ${err}`);
  }
  return { result: value, payloadHash: hash };
}

export function send(channel: string, args: unknown[]): void {
  // Encoded here, not later: Electron clones the arguments as `send` is called (and throws for a function).
  const encoded = args.map(encode);
  void tauri().invoke("ipc_send", { channel, args: wellFormed(encoded) });
}

export function sendSync(channel: string, args: unknown[]): unknown {
  const request = new XMLHttpRequest();
  request.open("POST", `${start.syncUrl}${encodeURIComponent(channel)}`, false);
  request.send(JSON.stringify(wellFormed(args.map(encode))));
  if (request.status !== 200) {
    throw new Error(`${channel}: ${request.status} ${request.responseText}`);
  }
  return decode(JSON.parse(request.responseText));
}

type Listener = (event: unknown, ...args: unknown[]) => void;

const listeners = new Map<string, Listener[]>();

export function on(channel: string, listener: Listener): void {
  const list = listeners.get(channel) ?? [];
  list.push(listener);
  listeners.set(channel, list);
}

export function off(channel: string, listener: Listener): void {
  const list = listeners.get(channel);
  if (!list) {
    return;
  }
  const at = list.lastIndexOf(listener);
  if (at >= 0) {
    list.splice(at, 1);
  }
}

/** The Rust side calls this for each event the main process sends to the windows. */
function deliver(channel: string, args: unknown[]): void {
  const list = listeners.get(channel);
  if (!list) {
    return;
  }
  const decoded = args.map(decode);
  for (const listener of [...list]) {
    try {
      listener({ sender: null }, ...decoded);
    } catch (err) {
      console.error(err);
    }
  }
}

// Where the Rust side reaches it (host.rs `deliver`): inside Tauri's own object, which its calls need
// at its name anyway, so that the page's `window` has no name of the bridge's.
Object.defineProperty(tauri(), "ppoIpc", { value: Object.freeze({ deliver }), enumerable: false });
