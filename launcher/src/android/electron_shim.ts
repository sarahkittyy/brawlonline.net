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

export const ipcRenderer = {
  invoke(name: string, ...args: any[]): Promise<any> {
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
      return mergeSettings(androidDefaultSettings({ replays: paths.replays || "" }), answer);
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
  handle() {},
  removeHandler() {},
};
export const BrowserWindow = {
  getAllWindows: () => [] as any[],
};

export default { ipcRenderer, contextBridge, shell, webUtils, ipcMain, BrowserWindow };
