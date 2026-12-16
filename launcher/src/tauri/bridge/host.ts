/**
 * The page's line to the app (src-tauri/app): calls by channel name, events from the app, and the
 * values the app put in the page before any script. Every call of the page's API ends up here.
 */
import { decode, encode, wellFormed } from "../codec";

type TauriInternals = {
  invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
  transformCallback: (callback: (answer: unknown) => void, once: boolean) => number;
  unregisterCallback: (id: number) => void;
};

/**
 * `send(channel, arg)` with `objects` (Files) alongside, which only the web view's own line can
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

/** What the app put in the page before any script (src-tauri/app/src/window.rs). */
export type BridgeStart = {
  /** "win32", "darwin" or "linux". */
  platform: string;
  /** The launcher's working folder, against which relative paths resolve. */
  cwd: string;
  /** Windows' per-drive working folders ("=C:" and so on), which path.resolve reads. */
  driveCwds: Record<string, string>;
  /** Where a `sendSync` asks: a URL the page fetches synchronously. */
  syncUrl: string;
  /** What Tauri wants with each call: for the one call written out by hand (`sendWithObjects`). */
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

/** `native`: the answer of one of the launcher's endpoints (false for electron-log's own channel). */
type InvokeAnswer = { native: boolean; value: unknown };

/** A call the app answers itself (names start with "ppo:"), not one of the launcher's endpoints. */
export async function hostCall<T>(name: string, payload: unknown = {}): Promise<T> {
  const answer = (await tauri().invoke("ipc_invoke", {
    channel: name,
    payload: wellFormed(encode(payload)),
  })) as InvokeAnswer;
  return decode(answer.value) as T;
}

/**
 * Calls the app's handler of `channel` with `payload`. An endpoint's answer comes back as
 * `{ result }` (utils/ipc.ts `MainEndpointResponse`); a failure rejects with
 * "Error invoking remote method '<channel>': " and the handler's error, which the page's messages
 * take off (common/disk_space.ts `withoutIpcPrefix`).
 */
export async function invoke(channel: string, payload?: unknown): Promise<unknown> {
  // Encoded before the call: a value that cannot be sent (a function, a symbol) throws here, not as
  // a failure of the handler.
  const encoded = encode(payload);
  let answer: InvokeAnswer;
  try {
    answer = (await tauri().invoke("ipc_invoke", { channel, payload: wellFormed(encoded) })) as InvokeAnswer;
  } catch (err) {
    throw new Error(`Error invoking remote method '${channel}': ${err}`);
  }
  const value = decode(answer.value);
  if (!answer.native) {
    // electron-log's own question (its options): the answer as it is.
    return value;
  }
  return { result: value };
}

/** Tells the app's listener of `channel`; nothing comes back. */
export function send(channel: string, ...args: unknown[]): void {
  // Encoded here, not later: the values are taken as they are when `send` is called (and a function throws).
  const encoded = args.map(encode);
  void tauri().invoke("ipc_send", { channel, args: wellFormed(encoded) });
}

/** Asks the app and waits for the answer: for what the page needs before its first script runs. */
export function sendSync(channel: string, ...args: unknown[]): unknown {
  const request = new XMLHttpRequest();
  request.open("POST", `${start.syncUrl}${encodeURIComponent(channel)}`, false);
  request.send(JSON.stringify(wellFormed(args.map(encode))));
  if (request.status !== 200) {
    throw new Error(`${channel}: ${request.status} ${request.responseText}`);
  }
  return decode(JSON.parse(request.responseText));
}

/** A listener of the events the app sends on a channel: the event's values. */
export type ChannelListener = (...args: unknown[]) => void;

const listeners = new Map<string, ChannelListener[]>();

/** Listens to the events the app sends on `channel`. */
export function on(channel: string, listener: ChannelListener): void {
  const list = listeners.get(channel) ?? [];
  list.push(listener);
  listeners.set(channel, list);
}

/** Stops `listener` (the last one added, if it was added more than once). */
export function off(channel: string, listener: ChannelListener): void {
  const list = listeners.get(channel);
  if (!list) {
    return;
  }
  const at = list.lastIndexOf(listener);
  if (at >= 0) {
    list.splice(at, 1);
  }
}

/** The app calls this for each event it sends to the page. */
function deliver(channel: string, args: unknown[]): void {
  const list = listeners.get(channel);
  if (!list) {
    return;
  }
  const decoded = args.map(decode);
  for (const listener of [...list]) {
    try {
      listener(...decoded);
    } catch (err) {
      console.error(err);
    }
  }
}

// Where the app reaches it (host.rs `deliver`): inside Tauri's own object, which its calls need at
// its name anyway, so that the page's `window` has no name of the bridge's.
Object.defineProperty(tauri(), "ppoIpc", { value: Object.freeze({ deliver }), enumerable: false });
