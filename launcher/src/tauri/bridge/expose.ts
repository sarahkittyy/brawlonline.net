/**
 * Puts an API on the page's `window` (window.launcher, window.__electronLog) as a copy that page
 * scripts cannot change or reach behind: every function is wrapped; what goes in and comes out of it
 * is copied; the API object is frozen all the way down; an error a function throws (or its promise
 * rejects with) reaches the page as a plain `Error` with the same message and nothing else (no
 * class, no extra fields), but for a rejection's `cancelled`: the player's own Cancel, which the page
 * does not show as an error.
 */

/** Lists and objects nested deeper than this are not copied (a list inside itself ends here). */
const MAX_DEPTH = 1000;
const TOO_DEEP = "The launcher's API copies values nested at most 1000 deep.";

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
      // (A value that cannot be copied throws its own TypeError at the page, not as the function's failure.)
      const copied = args.map((arg) => toPage(arg, new Map()));
      let result: unknown;
      try {
        result = fn(...copied);
      } catch (err) {
        throw thrownError(err, call);
      }
      return toPage(result, new Map());
    };
    // Bound, so that its text is "function () { [native code] }", not the bridge's code.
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
    // A list is copied item by item each time it is met (only objects are kept to be met again).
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

/** An error in a value or a rejection: the message (and `cancelled`), and a stack that is only its first line. */
function bridgeError(err: unknown): unknown {
  if (err instanceof Error) {
    const copy = new Error(err.message);
    copy.stack = `Error: ${err.message}`;
    if ((err as { cancelled?: unknown }).cancelled === true) {
      (copy as Error & { cancelled?: boolean }).cancelled = true;
    }
    return copy;
  }
  return toPage(err, new Map());
}

/**
 * An error a function of the API throws while the page waits in it: the page's copy has `message`
 * as an ordinary (enumerable) field, and its stack is the page's own from the call on.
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

/** Puts a copy of `api` on `window[key]`, which must not exist yet. */
export function exposeOnWindow(key: string, api: unknown): void {
  if (key in window) {
    throw new Error("Cannot bind an API on top of an existing property on the window object");
  }
  Object.defineProperty(window, key, {
    value: toPage(api, new Map(), true),
    enumerable: true,
    writable: false,
    configurable: false,
  });
}
