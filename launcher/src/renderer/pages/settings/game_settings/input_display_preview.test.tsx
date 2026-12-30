import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { InputDisplayPreview } from "./input_display_preview";

// A picture of 800 x 450 pixels: 8 pixels are 10 per mille across and 18 down.
const PICTURE = { x: 0, y: 0, left: 0, top: 0, right: 800, bottom: 450, width: 800, height: 450 };
// In the middle at x 400, y 411.
const VALUE = { enabled: true, x: 300, y: 700, width: 200 };

const view = () => {
  const onChange = vi.fn();
  render(<InputDisplayPreview value={VALUE} controller="gc" onChange={onChange} />);
  return onChange;
};

const pointer = (type: string, target: Element, init: MouseEventInit) => {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, ...init });
  Object.defineProperty(event, "pointerId", { value: 1 });
  fireEvent(target, event);
};
const grab = (testId = "input-display-box") => pointer("pointerdown", screen.getByTestId(testId), {});
const moveTo = (clientX: number, clientY: number, altKey = false) =>
  pointer("pointermove", screen.getByTestId("input-display-preview"), { clientX, clientY, altKey });
const letGo = () => pointer("pointerup", screen.getByTestId("input-display-preview"), {});
const guides = () => [
  screen.queryByTestId("input-display-guide-x") !== null,
  screen.queryByTestId("input-display-guide-y") !== null,
];

describe("InputDisplayPreview", () => {
  beforeEach(() => {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue({ ...PICTURE, toJSON: () => PICTURE });
    Element.prototype.setPointerCapture = vi.fn();
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    Reflect.deleteProperty(Element.prototype, "setPointerCapture");
  });

  it("snaps a moved box to the middle and shows the line until it is let go", () => {
    const onChange = view();
    expect(guides()).toEqual([false, false]);
    grab();
    moveTo(74, 0); // 7.5 per mille short of the middle
    expect(guides()).toEqual([true, false]);
    letGo();
    expect(guides()).toEqual([false, false]);
    expect(onChange).toHaveBeenCalledWith({ ...VALUE, x: 400 });
  });

  it("snaps both ways at once", () => {
    const onChange = view();
    grab();
    moveTo(84, -126);
    expect(guides()).toEqual([true, true]);
    letGo();
    expect(onChange).toHaveBeenCalledWith({ ...VALUE, x: 400, y: 411 });
  });

  it("lets a box go past the middle", () => {
    const onChange = view();
    grab();
    moveTo(80, 0);
    moveTo(96, 0);
    expect(guides()).toEqual([false, false]);
    letGo();
    expect(onChange).toHaveBeenCalledWith({ ...VALUE, x: 420 });
  });

  it("does not snap with Alt held", () => {
    const onChange = view();
    grab();
    moveTo(76, 0, true);
    expect(guides()).toEqual([false, false]);
    letGo();
    expect(onChange).toHaveBeenCalledWith({ ...VALUE, x: 395 });
  });

  it("does not move a box that is resized", () => {
    const onChange = view();
    grab("input-display-resize");
    moveTo(40, 0);
    expect(guides()).toEqual([false, false]);
    letGo();
    expect(onChange).toHaveBeenCalledWith({ ...VALUE, width: 225 });
  });
});
