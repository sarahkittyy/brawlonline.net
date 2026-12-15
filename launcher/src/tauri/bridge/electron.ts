/**
 * Stands in for the "electron" module where the launcher's preload script (src/main/preload.ts and
 * the modules' api.ts) is built for the Tauri launcher's page. The preload's code is unchanged; what
 * it asks of Electron is answered here.
 */
import { hostCall, invoke, off, on, send, sendSync, sendWithObjects } from "./host";

type Listener = (event: unknown, ...args: unknown[]) => void;

export const ipcRenderer = {
  invoke: (channel: string, ...args: unknown[]) => invoke(channel, args[0]),
  send: (channel: string, ...args: unknown[]) => send(channel, args),
  sendSync: (channel: string, ...args: unknown[]) => sendSync(channel, args),
  on(channel: string, listener: Listener) {
    on(channel, listener);
    return ipcRenderer;
  },
  addListener(channel: string, listener: Listener) {
    on(channel, listener);
    return ipcRenderer;
  },
  once(channel: string, listener: Listener) {
    const wrapped: Listener = (event, ...args) => {
      off(channel, wrapped);
      listener(event, ...args);
    };
    on(channel, wrapped);
    return ipcRenderer;
  },
  removeListener(channel: string, listener: Listener) {
    off(channel, listener);
    return ipcRenderer;
  },
  off(channel: string, listener: Listener) {
    off(channel, listener);
    return ipcRenderer;
  },
};

/**
 * Electron's shell functions convert their first argument before they act, and throw (at once, not
 * through the promise) when they cannot: with no argument, and with a value that is not text (null
 * is a path to them, an empty one, and is passed on). The texts are Electron 34's
 * (src-tauri/app/tests/golden/own_channels.golden.js `shell`): the value is named only when it is
 * undefined.
 */
function shellArgument(args: unknown[]): unknown {
  if (args.length === 0) {
    throw new Error("Insufficient number of arguments.");
  }
  const [value] = args;
  if (typeof value !== "string" && value !== null) {
    throw new Error(
      `Error processing argument at index 0, conversion failure from ${value === undefined ? "undefined" : ""}`,
    );
  }
  return value;
}

export const shell = {
  /** Resolves to "" when it opened, else the failure's text (Electron's shell.openPath). */
  openPath: (...args: unknown[]): Promise<string> => {
    const path = shellArgument(args);
    return hostCall<string>("ppo:shell.openPath", { path });
  },
  openExternal: (...args: unknown[]): Promise<void> => {
    const url = shellArgument(args);
    return hostCall<void>("ppo:shell.openExternal", { url });
  },
  showItemInFolder: (...args: unknown[]): void => {
    const path = shellArgument(args);
    void hostCall<void>("ppo:shell.showItemInFolder", { path });
  },
};

/** The disk paths already asked for. */
const filePaths = new WeakMap<File, string>();
let filesAsked = 0;

export const webUtils = {
  /** "" for a File that is not one from the disk, as in Electron. The page waits for the answer, as it did. */
  getPathForFile: (file: File): string => {
    // (Electron takes any Blob here, and has no path for one that is not a File.)
    if (!(file instanceof Blob)) {
      throw new Error("getPathForFile expected to receive a File object but one was not provided");
    }
    if (!(file instanceof File)) {
      return "";
    }
    const known = filePaths.get(file);
    if (known !== undefined) {
      return known;
    }
    // The page cannot read where a File came from; the web view can. The File goes to the Rust
    // side under an id (src-tauri/app/src/dropped_files.rs), which is then asked what path came
    // with it. Windows only so far.
    let path = "";
    const id = `${Date.now()}-${++filesAsked}`;
    try {
      if (sendWithObjects("ppo:filePathPosted", [id], [file])) {
        path = sendSync("ppo:filePath", [id]) as string;
      }
    } catch (err) {
      console.error(err);
    }
    filePaths.set(file, path);
    return path;
  },
};

/**
 * Electron's contextBridge: the page gets a copy of the API, never the preload's own objects. A
 * function is wrapped; what goes in and comes out of it is copied; the API object is frozen; an error it throws (or its
 * promise rejects with) reaches the page as a plain `Error` with the same message and nothing else
 * (no class, no extra fields). The preload here runs in the page's own world, so the copying that
 * Electron did between the two worlds is done by hand.
 */
/** Electron's contextBridge gives up past this many lists and objects inside each other (kMaxRecursion). */
const MAX_DEPTH = 1000;
const TOO_DEEP = "Electron contextBridge recursion depth exceeded.  Nested objects deeper than 1000 are not supported.";

function toPage(value: unknown, seen: Map<object, unknown>, api = false, depth = 0): unknown {
  if (depth >= MAX_DEPTH) {
    throw new TypeError(TOO_DEEP);
  }
  if (typeof value === "function") {
    const fn = value as (...args: unknown[]) => unknown;
    const known = seen.get(fn);
    if (known) {
      return known;
    }
    const call = (...args: unknown[]) => {
      // (A value Electron cannot copy throws its own TypeError at the page, not as the function's failure.)
      const copied = args.map((arg) => toPage(arg, new Map()));
      let result: unknown;
      try {
        result = fn(...copied);
      } catch (err) {
        throw thrownError(err, call);
      }
      return toPage(result, new Map());
    };
    // Bound: the page sees "function () { [native code] }" for it, as for Electron's own wrapper.
    const wrapper = call.bind(null);
    Object.defineProperty(wrapper, "name", { value: "" });
    seen.set(fn, wrapper);
    return api ? Object.freeze(wrapper) : wrapper;
  }
  if (value === null || typeof value !== "object") {
    return value;
  }
  if (value instanceof Promise) {
    return value.then(
      (result) => toPage(result, new Map()),
      (err) => {
        throw bridgeError(err);
      },
    );
  }
  if (value instanceof Error) {
    return bridgeError(value);
  }
  // DOM objects (a File, a Blob, an element) and binary data pass as they are.
  const proto = Object.getPrototypeOf(value);
  if (proto !== Object.prototype && proto !== null && !Array.isArray(value)) {
    if (value instanceof Date) {
      return new Date(value.getTime());
    }
    return value;
  }
  if (Array.isArray(value)) {
    // Electron copies a list item by item each time it meets it (only objects are kept to be met
    // again), so a list inside itself goes on until the depth limit.
    const copy: unknown[] = [];
    for (const item of value) {
      copy.push(toPage(item, seen, api, depth + 1));
    }
    return api ? Object.freeze(copy) : copy;
  }
  const known = seen.get(value);
  if (known) {
    return known;
  }
  const copy: Record<string, unknown> = {};
  seen.set(value, copy);
  for (const key of Object.keys(value)) {
    copy[key] = toPage((value as Record<string, unknown>)[key], seen, api, depth + 1);
  }
  // The API object itself is frozen all the way down; what its functions return is not.
  return api ? Object.freeze(copy) : copy;
}

/** An error in a value or a rejection: the message alone, and a stack that is only its first line. */
function bridgeError(err: unknown): unknown {
  if (err instanceof Error) {
    const copy = new Error(err.message);
    copy.stack = `Error: ${err.message}`;
    return copy;
  }
  return toPage(err, new Map());
}

/**
 * An error a function of the API throws while the page waits in it: Electron makes the page's copy
 * with `message` as an ordinary (enumerable) field, and its stack is the page's own from the call on.
 */
function thrownError(err: unknown, wrapper: (...args: unknown[]) => unknown): unknown {
  if (!(err instanceof Error)) {
    return toPage(err, new Map());
  }
  const copy = new Error();
  Object.defineProperty(copy, "message", {
    value: err.message,
    enumerable: true,
    writable: true,
    configurable: true,
  });
  const capture = (Error as unknown as { captureStackTrace?: (target: object, from: unknown) => void })
    .captureStackTrace;
  if (capture) {
    // After `message` is set, and from the page's call on (none of the bridge's own frames).
    capture(copy, wrapper);
  }
  return copy;
}

export const contextBridge = {
  exposeInMainWorld(key: string, api: unknown): void {
    if (key in window) {
      throw new Error("Cannot bind an API on top of an existing property on the window object");
    }
    Object.defineProperty(window, key, {
      value: toPage(api, new Map(), true),
      enumerable: true,
      writable: false,
      configurable: false,
    });
  },
};
