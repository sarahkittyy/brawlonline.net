import type { LiveGameEntry } from "@spectate/types";
import { renderHook } from "@testing-library/react";
import type React from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useMultiviewDrag } from "./use_multiview";

/** A pointer event as the window gets it (jsdom has no PointerEvent). */
const pointer = (type: string, x: number, init: { cancelable?: boolean } = {}) => {
  const ev = new MouseEvent(type, { clientX: x, clientY: 0, bubbles: true, cancelable: init.cancelable });
  Object.defineProperty(ev, "pointerId", { value: 1 });
  return ev;
};

const game = { id: "s1", players: [{ uid: "other" }] } as unknown as LiveGameEntry;

describe("dragging a Spectate row onto Multiview", () => {
  const dragStart = vi.fn();
  const dragEnd = vi.fn();
  let row: HTMLButtonElement;
  beforeEach(() => {
    dragStart.mockReset().mockResolvedValue(true);
    dragEnd.mockReset().mockResolvedValue(null);
    (window as any).launcher = { spectate: { multiviewDragStart: dragStart, multiviewDragEnd: dragEnd } };
    row = document.createElement("button");
    document.body.appendChild(row);
  });

  const press = () => {
    const { result } = renderHook(() => useMultiviewDrag("me", true));
    const down = { button: 0, currentTarget: row, pointerId: 1, pointerType: "mouse", clientX: 0, clientY: 0 };
    result.current!.onPointerDown(down as unknown as React.PointerEvent<HTMLElement>, game);
    return result.current!;
  };

  it("keeps the browser's own drag of a picture in the row from taking the press", () => {
    press();
    const native = new Event("dragstart", { bubbles: true, cancelable: true });
    row.dispatchEvent(native);
    expect(native.defaultPrevented).toBe(true);
    window.dispatchEvent(pointer("pointermove", 20));
    expect(dragStart).toHaveBeenCalledWith("me", "s1", true);
    window.dispatchEvent(pointer("pointerup", 20));
    expect(dragEnd).toHaveBeenCalledWith(true, false);
    // The press is over: the browser's drag is its own again.
    const later = new Event("dragstart", { bubbles: true, cancelable: true });
    row.dispatchEvent(later);
    expect(later.defaultPrevented).toBe(false);
  });

  it("tells the app when it loses the pointer before the release, instead of cancelling", () => {
    const drag = press();
    window.dispatchEvent(pointer("pointermove", 20));
    window.dispatchEvent(pointer("pointercancel", 20));
    expect(dragEnd).toHaveBeenCalledWith(false, true);
    expect(drag.endedDrag()).toBe(true);
    // Its listeners are gone: a later release says nothing more.
    window.dispatchEvent(pointer("pointerup", 20));
    expect(dragEnd).toHaveBeenCalledTimes(1);
  });

  it("tells it as well when the row loses its hold on the pointer", () => {
    press();
    window.dispatchEvent(pointer("pointermove", 20));
    row.dispatchEvent(pointer("lostpointercapture", 20));
    expect(dragEnd).toHaveBeenCalledWith(false, true);
  });

  it("is a click under the drag distance", () => {
    press();
    window.dispatchEvent(pointer("pointermove", 3));
    window.dispatchEvent(pointer("pointerup", 3));
    expect(dragStart).not.toHaveBeenCalled();
    expect(dragEnd).not.toHaveBeenCalled();
  });
});
