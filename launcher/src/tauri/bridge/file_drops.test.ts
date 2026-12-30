// @vitest-environment jsdom
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import { watchFileDrops } from "./file_drops";

// What the app puts in the page before the bridge (host.ts reads them as it loads).
const internals = vi.hoisted(() => {
  const made: { ppoIpc?: { deliver: (channel: string, args: unknown[]) => void } } = {};
  Object.assign(window, { __TAURI_INTERNALS__: made, __PPO_BRIDGE_START__: { platform: "linux" } });
  return made;
});

type Transfer = { types: string[]; files: File[]; dropEffect: string };

// jsdom has neither.
class FakeDataTransfer {
  files: File[] = [];
  dropEffect = "none";
  items = { add: (file: File) => void this.files.push(file) };
  get types() {
    return this.files.length > 0 ? ["Files"] : [];
  }
}
class FakeDragEvent extends MouseEvent {
  dataTransfer: Transfer | null;
  constructor(type: string, init: MouseEventInit & { dataTransfer?: Transfer }) {
    super(type, init);
    this.dataTransfer = init.dataTransfer ?? null;
  }
}

const ISO = { name: "Brawl (USA).iso", size: 8511160320, lastModified: 1766000000000 };
const tell = (files: unknown[]) => internals.ppoIpc!.deliver("ppo:draggedFiles", [files]);

/** An event of the web view's own, at the page's drop area. */
function fromTheWebView(type: string, types: string[]) {
  const given: Transfer = { types, files: [], dropEffect: "none" };
  const event = new FakeDragEvent(type, { bubbles: true, cancelable: true, clientX: 12, dataTransfer: given });
  return { event, given };
}

describe("files dropped on the page on Linux", () => {
  let area: HTMLElement;
  let seen: { type: string; types: string[]; files: File[]; x: number }[];

  beforeAll(() => {
    vi.stubGlobal("DataTransfer", FakeDataTransfer);
    vi.stubGlobal("DragEvent", FakeDragEvent);
    watchFileDrops();
  });

  beforeEach(() => {
    area = document.body.appendChild(document.createElement("div"));
    seen = [];
    for (const type of ["dragenter", "dragover", "dragleave", "drop"]) {
      area.addEventListener(type, (e) => {
        const { dataTransfer, clientX } = e as unknown as FakeDragEvent;
        seen.push({ type, types: [...dataTransfer!.types], files: [...dataTransfer!.files], x: clientX });
        e.preventDefault();
      });
    }
  });

  afterEach(() => {
    tell([]);
    area.remove();
  });

  it("reach it with their name, size and time where WebKitGTK gives none", () => {
    tell([ISO]);
    const over = fromTheWebView("dragover", ["text/uri-list", "text/html"]);
    area.dispatchEvent(over.event);
    const drop = fromTheWebView("drop", ["text/uri-list", "text/html"]);
    area.dispatchEvent(drop.event);

    expect(seen.map((s) => [s.type, s.types, s.x])).toEqual([
      ["dragover", ["Files"], 12],
      ["drop", ["Files"], 12],
    ]);
    const [file] = seen[1].files;
    expect(file).toBeInstanceOf(File);
    expect({ name: file.name, size: file.size, lastModified: file.lastModified }).toEqual(ISO);
    // The web view is told that the page takes them.
    expect(over.event.defaultPrevented && drop.event.defaultPrevented).toBe(true);
    expect(over.given.dropEffect).toBe("copy");
  });

  it("are left to the web view that gives them itself", () => {
    tell([ISO]);
    const { event, given } = fromTheWebView("drop", ["Files", "text/uri-list"]);
    area.dispatchEvent(event);
    expect(seen).toHaveLength(1);
    expect(seen[0].types).toEqual(given.types);
  });

  it("are not put in a drag that holds none", () => {
    // A link after files that were dragged away again, and a drag of the page's own.
    tell([ISO]);
    area.dispatchEvent(fromTheWebView("dragover", ["text/plain"]).event);
    tell([]);
    area.dispatchEvent(fromTheWebView("drop", ["text/uri-list"]).event);
    expect(seen.map((s) => s.files)).toEqual([[], []]);
  });

  it("are not refused for the page where it does not take them", () => {
    tell([ISO]);
    const { event } = fromTheWebView("dragover", ["text/uri-list"]);
    document.body.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
  });
});
