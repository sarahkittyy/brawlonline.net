import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { HowToPlayDialogView } from "./how_to_play_dialog_view";

afterEach(cleanup);

describe("How do you want to play?", () => {
  it("has Sarah's two answers, Lowest checked and recommended, and gives the one picked on Ok", () => {
    const onDone = vi.fn();
    const { getByTestId, getByText } = render(<HowToPlayDialogView open={true} onDone={onDone} />);
    expect(getByText("How do you want to play?")).toBeTruthy();
    expect(getByTestId("how-to-play-lowest").getAttribute("aria-checked")).toBe("true");
    expect(getByTestId("how-to-play-lowest").textContent).toBe("Lowest input delay possibleRecommended");
    expect(getByTestId("how-to-play-offline").textContent).toBe("Match offline always");
    expect(getByText("You can change this later in Settings > Game")).toBeTruthy();
    fireEvent.click(getByTestId("how-to-play-offline"));
    expect(getByTestId("how-to-play-offline").getAttribute("aria-checked")).toBe("true");
    fireEvent.click(getByTestId("how-to-play-ok"));
    expect(onDone).toHaveBeenCalledWith("offline", true);
  });

  it("has Same delay offline checked, and gives it unchecked", () => {
    const onDone = vi.fn();
    const { getByTestId } = render(<HowToPlayDialogView open={true} onDone={onDone} />);
    const box = getByTestId("how-to-play-offline-too");
    expect(box.textContent).toBe("Same delay offline");
    expect(box.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(box);
    expect(box.getAttribute("aria-checked")).toBe("false");
    fireEvent.click(getByTestId("how-to-play-ok"));
    expect(onDone).toHaveBeenCalledWith("lowest", false);
  });
});
