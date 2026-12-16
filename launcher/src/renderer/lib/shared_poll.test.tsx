import { act, renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { useSharedPoll } from "./shared_poll";

describe("useSharedPoll", () => {
  it("lets the user asking most often poll, and another take over when it goes", () => {
    const slow = renderHook(({ ms }: { ms: number | false }) => useSharedPoll("list-a", ms), {
      initialProps: { ms: 20_000 as number | false },
    });
    expect(slow.result.current).toBe(20_000);

    const fast = renderHook(() => useSharedPoll("list-a", 4000));
    const fast2 = renderHook(() => useSharedPoll("list-a", 4000));
    expect(fast.result.current).toBe(4000);
    expect(fast2.result.current).toBe(false);
    expect(slow.result.current).toBe(false);

    // Another list polls on its own.
    const other = renderHook(() => useSharedPoll("list-b", 60_000));
    expect(other.result.current).toBe(60_000);

    act(() => fast.unmount());
    expect(fast2.result.current).toBe(4000);
    expect(slow.result.current).toBe(false);
    act(() => fast2.unmount());
    expect(slow.result.current).toBe(20_000);

    // Not wanted (quiet, a feed carries it): nobody polls.
    slow.rerender({ ms: false });
    expect(slow.result.current).toBe(false);
    slow.unmount();
    other.unmount();
  });
});
