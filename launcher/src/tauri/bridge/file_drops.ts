/**
 * Linux: files dragged over the page and dropped on it (bug report #1153). WebKitGTK gives a page no
 * dropped file from 2.52 on (WebCore's `DataTransfer::allowsFileAccess`: off until WebKit's bug 271957
 * is resolved): such a drag has the type "text/uri-list" but not "Files", and its `files` are none, so
 * the page took no drop at all. The app is told what the drag holds (src-tauri/app/src/linux/webview.rs
 * `follow_drops`) and says so here (`ppo:draggedFiles`); each of the drag's events is then sent on to the
 * page as one that holds those files. Where the web view gives the files itself, the events stay as they are.
 *
 * The files sent on have their name, size and time, not their bytes: the page asks where a File is
 * (files.ts `getPathForFile`) and leaves reading it to the app.
 */
import { on, start } from "./host";

type DraggedFile = { name: string; size: number; lastModified: number };

/** The files of the drag over the window, as the app told of them. */
let dragged: File[] = [];

function fileOf({ name, size, lastModified }: DraggedFile): File {
  const file = new File([], name, { lastModified });
  Object.defineProperty(file, "size", { value: size });
  return file;
}

function sendOn(event: DragEvent): void {
  const given = event.dataTransfer;
  // "Files": from a web view that gives them, or sent on already. No list: one of the page's own drags, after files
  // that left the window again.
  if (!dragged.length || !given?.types.includes("text/uri-list") || given.types.includes("Files")) {
    return;
  }
  event.stopImmediatePropagation();
  const dataTransfer = new DataTransfer();
  for (const file of dragged) {
    dataTransfer.items.add(file);
  }
  if (event.type === "drop") {
    dragged = [];
  }
  const { bubbles, cancelable, composed, view, detail, relatedTarget, button, buttons } = event;
  const { screenX, screenY, clientX, clientY, ctrlKey, shiftKey, altKey, metaKey } = event;
  const filled = new DragEvent(event.type, {
    ...{ bubbles, cancelable, composed, view, detail, relatedTarget, button, buttons },
    ...{ screenX, screenY, clientX, clientY, ctrlKey, shiftKey, altKey, metaKey },
    dataTransfer,
  });
  if (!event.target?.dispatchEvent(filled)) {
    // Taken by the page.
    event.preventDefault();
    given.dropEffect = "copy";
  }
}

export function watchFileDrops(): void {
  if (start.platform !== "linux") {
    return;
  }
  on("ppo:draggedFiles", (files) => {
    dragged = (files as DraggedFile[]).map(fileOf);
  });
  for (const type of ["dragenter", "dragover", "dragleave", "drop"] as const) {
    window.addEventListener(type, sendOn, { capture: true });
  }
}
