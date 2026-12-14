/**
 * What a page script can ask of its window and that WebView2 answers otherwise than Electron 34
 * (src-tauri/app/PORT_NOTES.md, "Differences that remain" and "Closing (22d)"). Each answer is set to
 * Electron's; nothing here is read by the launcher's page itself.
 *
 * The replaced functions keep their names and lengths (`fetch`, `query`, `get outerWidth`), but
 * their text (`String(fetch)`) is this file's, not "[native code]".
 */
import { on, send, sendSync, start } from "./host";

/** `{ get name() {...} }`'s getter: a function named "get name", with no `prototype`, as a native getter. */
function getter<T>(name: string, read: () => T): () => T {
  return Object.getOwnPropertyDescriptor(
    {
      get [name]() {
        return read();
      },
    },
    name,
  )!.get as () => T;
}

/**
 * Edge's own fields of `window.chrome` (`loadTimes`, `csi`, `app`), which Electron's Chromium has
 * not: its `chrome` is an empty object. `chrome.webview` is the web view's line to the Rust side
 * (wry's `window.ipc` and the dropped files' path use it) and stays.
 */
function removeEdgeExtras(): void {
  const remove = (): void => {
    const chrome = (window as unknown as { chrome?: Record<string, unknown> }).chrome;
    for (const name of ["loadTimes", "csi", "app"]) {
      if (chrome && Object.getOwnPropertyDescriptor(chrome, name)?.configurable) {
        delete chrome[name];
      }
    }
  };
  remove();
  // Edge adds `app` again once the document is there (seen in some starts, not others).
  document.addEventListener("DOMContentLoaded", remove, { once: true });
  window.addEventListener("load", remove, { once: true });
}

/**
 * `screenX`/`screenLeft`, `screenY`/`screenTop`, `outerWidth`, `outerHeight`: the window's own
 * rectangle with its frame, in the page's pixels, as Chromium gives them in Electron. WebView2 gives
 * the web view's (its place in the window's client area, and its size). The Rust side answers the
 * rectangle at start and tells every change (src-tauri/app/src/window.rs `window_rect`).
 */
function windowRectangle(): void {
  let rect = sendSync("ppo:windowRect", []) as number[] | null;
  if (!Array.isArray(rect) || rect.length !== 4) {
    return;
  }
  on("ppo:windowRect", (_, next) => {
    if (Array.isArray(next) && next.length === 4) {
      rect = next as number[];
    }
  });
  const fields: [string, number][] = [
    ["screenX", 0],
    ["screenY", 1],
    ["outerWidth", 2],
    ["outerHeight", 3],
    ["screenLeft", 0],
    ["screenTop", 1],
  ];
  for (const [name, index] of fields) {
    const native = Object.getOwnPropertyDescriptor(window, name);
    if (!native?.configurable || !native.get) {
      continue;
    }
    // [Replaceable]: a value set by the page becomes the page's own field, as in Chromium.
    const set = Object.getOwnPropertyDescriptor(
      {
        set [name](value: unknown) {
          Object.defineProperty(window, name, { value, writable: true, enumerable: true, configurable: true });
        },
      },
      name,
    )!.set;
    Object.defineProperty(window, name, {
      get: getter(name, () => rect![index]),
      set,
      enumerable: native.enumerable,
      configurable: true,
    });
  }
}

/**
 * Electron grants every permission without asking (no check handler is set), so a page that asks
 * ahead hears "granted"; WebView2 keeps no permission for the launcher's own scheme and says
 * "prompt" (a request is still granted at once: webview_windows.rs `PermissionRequested`). The
 * answers are Electron's; a name the engine does not know still fails as the engine fails it.
 */
function permissionsGranted(): void {
  const nativeQuery = Permissions.prototype.query;
  Permissions.prototype.query = {
    query(this: Permissions, descriptor: PermissionDescriptor) {
      return nativeQuery.call(this, descriptor).then((status) => {
        Object.defineProperty(status, "state", { get: getter("state", () => "granted"), configurable: true });
        return status;
      });
    },
  }.query;
  const native = Object.getOwnPropertyDescriptor(Notification, "permission");
  if (native?.configurable) {
    Object.defineProperty(Notification, "permission", {
      get: getter("permission", () => "granted"),
      enumerable: native.enumerable,
      configurable: true,
    });
  }
  const storage = StorageManager.prototype;
  const { persisted, persist } = storage;
  storage.persisted = {
    persisted(this: StorageManager) {
      return persisted.call(this).then(() => true);
    },
  }.persisted;
  storage.persist = {
    persist(this: StorageManager) {
      return persist.call(this).then(() => true);
    },
  }.persist;
}

/**
 * A `fetch` of a game asset (game-asset://cache/...) answers in Electron with `type` "basic"
 * (Electron's own loader for the scheme is not a CORS one); WebView2 sees another origin that allows
 * the page and says "cors". Status, headers and bytes are the same in both.
 */
function gameAssetFetchBasic(): void {
  const nativeFetch = window.fetch;
  window.fetch = {
    fetch(input: RequestInfo | URL, ...rest: [RequestInit?]) {
      return nativeFetch.call(window, input, ...rest).then((response) => {
        if (response.type === "cors" && response.url.startsWith("game-asset:")) {
          Object.defineProperty(response, "type", { get: getter("type", () => "basic"), configurable: true });
        }
        return response;
      });
    },
  }.fetch;
}

/**
 * Electron's window sees only the keys the page left alone (Chromium hands it a key the page did not
 * `preventDefault`; root_view.cc `HandleKeyEvent`): Alt pressed and let go with nothing between
 * shows the menu bar, Alt with a menu's letter opens that menu, and a menu's accelerator (Ctrl+O,
 * Ctrl+W, F11...) runs its item. After the page's own listeners, the Rust side is told of each key
 * that may be one of those (src-tauri/app/src/menu.rs `PageKey`).
 */
function menuKeysAfterThePage(): void {
  // (Elsewhere the menu takes its keys itself.)
  if (start.platform !== "win32") {
    return;
  }
  const ALT = 18;
  // Alt went down, left alone, and no other key the page left alone since (`menu_bar_alt_pressed_`).
  let altAlone = false;
  const afterThePage = (event: KeyboardEvent): void => {
    setTimeout(() => {
      if (event.defaultPrevented) {
        return;
      }
      const isAlt = event.keyCode === ALT;
      const down = event.type === "keydown";
      const tell = (alone: boolean): void =>
        send("ppo:menuKey", [
          { keyCode: event.keyCode, control: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, altAlone: alone },
        ]);
      if (isAlt) {
        if (down) {
          // (AltGr is Ctrl with the right Alt: not that.)
          altAlone = !(event.ctrlKey && event.location === KeyboardEvent.DOM_KEY_LOCATION_RIGHT);
        } else if (altAlone) {
          altAlone = false;
          tell(true);
        }
        return;
      }
      altAlone = false;
      const fKey = event.keyCode >= 112 && event.keyCode <= 135;
      if (down && (event.ctrlKey || event.altKey || fKey)) {
        tell(false);
      }
    }, 0);
  };
  window.addEventListener("keydown", afterThePage, { capture: true });
  window.addEventListener("keyup", afterThePage, { capture: true });
}

/**
 * Electron shows the window at `ready-to-show`, its page's first paint with something in it; the
 * Rust side waits for this (window.rs `first_paint`).
 */
function tellFirstPaint(): void {
  let told = false;
  const tell = (): void => {
    if (!told) {
      told = true;
      observer.disconnect();
      send("ppo:firstPaint", []);
    }
  };
  const painted = (): boolean => performance.getEntriesByName("first-contentful-paint").length > 0;
  const observer = new PerformanceObserver(() => painted() && tell());
  observer.observe({ type: "paint", buffered: true });
  // The observer's callback waits for the page's other work; each frame looks sooner.
  const eachFrame = (): void => {
    if (painted()) {
      tell();
    } else if (!told) {
      requestAnimationFrame(eachFrame);
    }
  };
  requestAnimationFrame(eachFrame);
}

export function likeElectron(): void {
  removeEdgeExtras();
  windowRectangle();
  permissionsGranted();
  gameAssetFetchBasic();
  menuKeysAfterThePage();
  tellFirstPaint();
}
