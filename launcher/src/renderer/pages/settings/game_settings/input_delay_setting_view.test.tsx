import {
  INPUT_DELAY_MATCH_OFFLINE,
  INPUT_DELAY_NORMAL,
  INPUT_DELAY_SMOOTH,
  inputDelayFromFrames,
} from "@common/input_delay";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { InputDelaySettingView } from "./input_delay_setting_view";

afterEach(cleanup);

const view = (value: number, offline = true, offlineFrames = 1) => {
  const onChange = vi.fn();
  const onOfflineChange = vi.fn();
  const r = render(
    <InputDelaySettingView
      value={value}
      offline={offline}
      offlineFrames={offlineFrames}
      onChange={onChange}
      onOfflineChange={onOfflineChange}
    />,
  );
  return { ...r, onChange, onOfflineChange };
};

describe("Input Delay", () => {
  it("lights the way the setting is, and says what each sets", () => {
    const { getByTestId } = view(INPUT_DELAY_NORMAL);
    expect(getByTestId("input-delay-lowest").getAttribute("aria-checked")).toBe("true");
    expect(getByTestId("input-delay-offline").getAttribute("aria-checked")).toBe("false");
    expect(getByTestId("input-delay-lowest").textContent).toContain("Automatic · Normal");
    expect(getByTestId("input-delay-offline").textContent).toContain("Fixed · 2 frames");
    expect(getByTestId("input-delay-value").textContent).toBe("Normal");
  });

  it("lights neither for a delay set by hand", () => {
    const { getByTestId } = view(INPUT_DELAY_SMOOTH);
    expect(getByTestId("input-delay-lowest").getAttribute("aria-checked")).toBe("false");
    expect(getByTestId("input-delay-offline").getAttribute("aria-checked")).toBe("false");
    expect(getByTestId("input-delay-value").textContent).toBe("Smooth");
  });

  it("sets a way, and goes to Fixed at its frames", () => {
    const { getByTestId, onChange } = view(INPUT_DELAY_NORMAL);
    fireEvent.click(getByTestId("input-delay-offline"));
    expect(onChange).toHaveBeenLastCalledWith(INPUT_DELAY_MATCH_OFFLINE);
    fireEvent.click(getByTestId("input-delay-fixed"));
    expect(onChange).toHaveBeenLastCalledWith(inputDelayFromFrames(2));
  });

  it("lights Match Offline for itself, not for 2 frames set by hand", () => {
    expect(view(INPUT_DELAY_MATCH_OFFLINE).getByTestId("input-delay-offline").getAttribute("aria-checked")).toBe(
      "true",
    );
    cleanup();
    const { getByTestId } = view(inputDelayFromFrames(2));
    expect(getByTestId("input-delay-offline").getAttribute("aria-checked")).toBe("false");
    expect(getByTestId("input-delay-value").textContent).toBe("2 frames");
  });

  it("shows Match Offline as 2 frames", () => {
    const { getByTestId } = view(INPUT_DELAY_MATCH_OFFLINE, true, 2);
    expect(getByTestId("input-delay-offline").textContent).toContain("Fixed · 2 frames");
    expect(getByTestId("input-delay-value").textContent).toBe("2 frames");
    expect(getByTestId("input-delay-offline-frames").textContent).toBe("2 frames");
  });

  it("shows Fixed's frames, and the offline switch with the frames it plays", () => {
    const { getByTestId, onOfflineChange } = view(inputDelayFromFrames(3), true, 3);
    expect(getByTestId("input-delay-value").textContent).toBe("3 frames");
    expect(getByTestId("input-delay-offline-frames").textContent).toBe("3 frames");
    fireEvent.click(getByTestId("input-delay-same-offline").querySelector("input")!);
    expect(onOfflineChange).toHaveBeenCalledWith(false);
  });

  it("hides the offline frames while the switch is off", () => {
    const { queryByTestId } = view(INPUT_DELAY_NORMAL, false);
    expect(queryByTestId("input-delay-offline-frames")).toBeNull();
  });

  it("supports fixed half-frame delays (1.5 and 2.5 frames)", () => {
    const { getByTestId, getByText, onChange } = view(inputDelayFromFrames(1.5), true, 1);
    expect(getByTestId("input-delay-value").textContent).toBe("1.5 frames");
    fireEvent.click(getByText("2.5"));
    expect(onChange).toHaveBeenLastCalledWith(inputDelayFromFrames(2.5));
  });
});
