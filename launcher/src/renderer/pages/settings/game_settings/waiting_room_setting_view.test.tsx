import type { WaitingRoomSettings } from "@settings/types";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { WaitingRoomSettingView } from "./waiting_room_setting_view";

const view = (value: WaitingRoomSettings) => {
  const onChange = vi.fn();
  render(<WaitingRoomSettingView value={value} onChange={onChange} />);
  return onChange;
};

describe("WaitingRoomSettingView", () => {
  afterEach(cleanup);

  it("shows a level and a character only for a CPU, and keeps them for the next time", () => {
    const onChange = view({ cpu: false, level: 9, character: 7 });
    expect(screen.queryByRole("slider")).toBeNull();
    fireEvent.click(screen.getByRole("radio", { name: "CPU" }));
    expect(onChange).toHaveBeenCalledWith({ cpu: true, level: 9, character: 7 });
  });

  it("takes levels 0 to 9", () => {
    const onChange = view({ cpu: true, level: 5, character: -1 });
    const slider = screen.getByRole("slider", { name: "Level" });
    expect([slider.getAttribute("min"), slider.getAttribute("max")]).toEqual(["0", "9"]);
    fireEvent.change(slider, { target: { value: 0 } });
    expect(onChange).toHaveBeenCalledWith({ cpu: true, level: 0, character: -1 });
  });

  it.each([
    [-1, "Random"],
    [-2, "Same as yours"],
    [0x07, "Fox"],
    [0x32, "Roy"],
  ])("names character %i %s", (character, name) => {
    view({ cpu: true, level: 5, character });
    expect(screen.getByRole("button", { name })).toBeTruthy();
  });

  it.each([
    ["button", "Fox", 0x07],
    ["button", "Ice Climbers", 0x10],
    ["button", "Knuckles", 0x35],
    ["radio", "Same as yours", -2],
  ])("picks by a %s: %s", (role, name, character) => {
    const onChange = view({ cpu: true, level: 5, character: -1 });
    fireEvent.click(screen.getByRole("button", { name: "Random" }));
    fireEvent.click(screen.getByRole(role, { name }));
    expect(onChange).toHaveBeenCalledWith({ cpu: true, level: 5, character });
  });
});
