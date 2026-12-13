import { fireEvent, render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { JoinCodeBox } from "./join_code_box";

describe("JoinCodeBox", () => {
  it("joins a code typed with an O for its Q (bug report #643)", () => {
    const onJoin = vi.fn(() => Promise.resolve(true));
    const { getByTestId } = render(<JoinCodeBox onJoin={onJoin} joining={false} disabled={false} />);
    const box = getByTestId("room-code") as HTMLInputElement;
    fireEvent.change(box, { target: { value: "skon" } });
    expect(box.value).toBe("SKQN");
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onJoin).toHaveBeenCalledWith("SKQN");
  });
});
