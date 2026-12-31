import { cleanup, render, screen } from "@testing-library/react";
import React from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setAnimationsOff } from "@/lib/motion/animations_off";

import { useFoldMotion } from "./use_fold_motion";

const Column = ({ folded, open = 216 }: { folded: boolean; open?: number }) => {
  const ref = React.useRef<HTMLElement>(null);
  useFoldMotion(ref, folded, { open, folded: 61 });
  return <aside ref={ref} data-testid="column" />;
};

let progress = 1;
const animate = vi.fn((_frames: Keyframe[], _options: unknown) => {
  const animation: any = { effect: { getComputedTiming: () => ({ progress }) } };
  animation.cancel = () => animation.oncancel?.();
  return animation;
});

beforeEach(() => {
  progress = 1;
  animate.mockClear();
  (HTMLElement.prototype as any).animate = animate;
});
afterEach(() => {
  cleanup();
  setAnimationsOff(false);
  delete (HTMLElement.prototype as any).animate;
});

const starts = () => animate.mock.calls.map(([frames]) => frames[0].width);

describe("a side column's fold", () => {
  it("slides from the width it had, and only when it folds or opens", () => {
    const { rerender } = render(<Column folded={false} />);
    rerender(<Column folded={false} open={300} />);
    expect(animate).not.toHaveBeenCalled();
    rerender(<Column folded={true} open={300} />);
    expect(starts()).toEqual(["300px"]);
    expect(screen.getByTestId("column").hasAttribute("data-opening")).toBe(false);
  });

  it("goes on from where it is when it is turned round, its content at full width while it opens", () => {
    const { rerender } = render(<Column folded={true} open={261} />);
    rerender(<Column folded={false} open={261} />);
    expect(screen.getByTestId("column").hasAttribute("data-opening")).toBe(true);
    progress = 0.25;
    rerender(<Column folded={true} open={261} />);
    expect(starts()).toEqual(["61px", "111px"]);
    expect(screen.getByTestId("column").hasAttribute("data-opening")).toBe(false);
  });

  it("jumps with the animations off", () => {
    setAnimationsOff(true);
    const { rerender } = render(<Column folded={true} />);
    rerender(<Column folded={false} />);
    expect(animate).not.toHaveBeenCalled();
  });
});
