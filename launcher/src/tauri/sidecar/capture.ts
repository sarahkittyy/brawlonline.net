/**
 * The sidecar's hold on Electron's IPC (see main.ts). Loaded before anything else of the launcher's:
 * electron-log and the modules register their handlers as they load, and those registrations have to
 * land here, not in Electron's own ipcMain.
 */
/* eslint-disable @typescript-eslint/no-explicit-any */
import { app, BrowserWindow, ipcMain } from "electron";

import { encode } from "../codec";

export type InvokeHandler = (event: unknown, ...args: unknown[]) => unknown;
export type SendListener = (
  event: { returnValue?: unknown; sender: unknown; reply: () => void },
  ...args: unknown[]
) => void;

export const invokeHandlers = new Map<string, InvokeHandler>();
export const sendListeners = new Map<string, SendListener[]>();

ipcMain.handle = ((channel: string, handler: InvokeHandler) => {
  if (invokeHandlers.has(channel)) {
    throw new Error(`Attempted to register a second handler for '${channel}'`);
  }
  invokeHandlers.set(channel, handler);
}) as typeof ipcMain.handle;
ipcMain.handleOnce = ipcMain.handle;
ipcMain.removeHandler = (channel: string) => {
  invokeHandlers.delete(channel);
};
const addSendListener = (channel: string, listener: SendListener) => {
  sendListeners.set(channel, [...(sendListeners.get(channel) ?? []), listener]);
  return ipcMain;
};
ipcMain.on = addSendListener as unknown as typeof ipcMain.on;
ipcMain.addListener = addSendListener as unknown as typeof ipcMain.addListener;

// ---- the app's `quit` listeners (the replay workers' end, an update's install on quit) ----
// In the Electron launcher the process went on for a while after `quit` (its window and web view
// closing), long enough for the listeners' work to end and log ("Worker pool terminated"). This
// process has no window and ends at once: the listeners are kept here instead, and main.ts runs them
// at the end of `will-quit` and waits for what they started, as the Rust side's quit steps will.

type QuitListener = (event: unknown, exitCode: number) => unknown;
const quitListeners: { listener: QuitListener; once: boolean }[] = [];

const appOn = app.on.bind(app);
const appOnce = app.once.bind(app);
const keepQuitListener = (once: boolean) =>
  ((name: string, listener: (...args: any[]) => void) => {
    if (name !== "quit") {
      return once ? appOnce(name as any, listener) : appOn(name as any, listener);
    }
    quitListeners.push({ listener, once });
    return app;
  }) as typeof app.on;
app.on = keepQuitListener(false);
app.addListener = app.on;
app.once = keepQuitListener(true) as typeof app.once;

/** Electron's `quit` event (its listeners in order, with the exit code), and what they started, settled. */
export async function runQuitListeners(exitCode: number) {
  const running: unknown[] = [];
  for (const entry of [...quitListeners]) {
    if (entry.once) {
      quitListeners.splice(quitListeners.indexOf(entry), 1);
    }
    try {
      running.push(entry.listener({ preventDefault: () => undefined }, exitCode));
    } catch (err) {
      // An emitter's listener that throws is an uncaught exception.
      process.nextTick(() => {
        throw err;
      });
    }
  }
  await Promise.allSettled(running);
}

// ---- the line to the Tauri launcher: one JSON message per line ----

type Line = { write: (text: string) => void };

let line: Line | null = null;
const unsent: string[] = [];

export function post(message: unknown) {
  const text = `${JSON.stringify(message)}\n`;
  if (line) {
    line.write(text);
  } else {
    unsent.push(text);
  }
}

/** The line is up: what was posted before it goes first. */
export function setLine(connected: Line) {
  line = connected;
  for (const text of unsent.splice(0)) {
    connected.write(text);
  }
}

/** What the page's window is to the modules: events for it go down the line. */
export const pageContents = new Proxy(
  {
    send(channel: string, ...args: unknown[]) {
      post({ type: "event", channel, args: args.map(encode) });
    },
    isDestroyed: () => false,
  } as Record<string, unknown>,
  { get: (target, key: string) => target[key] ?? (() => undefined) },
);
const pageWindow = new Proxy(
  { webContents: pageContents, isDestroyed: () => false, isMinimized: () => false } as Record<string, unknown>,
  { get: (target, key: string) => target[key] ?? (() => undefined) },
);
BrowserWindow.getAllWindows = () => [pageWindow as unknown as BrowserWindow];
BrowserWindow.getFocusedWindow = () => pageWindow as unknown as BrowserWindow;
