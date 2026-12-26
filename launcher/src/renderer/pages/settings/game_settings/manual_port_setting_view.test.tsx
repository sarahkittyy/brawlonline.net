import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ManualPortSettingView } from "./manual_port_setting_view";

const view = (props: Partial<React.ComponentProps<typeof ManualPortSettingView>> = {}) => {
  const onChange = vi.fn();
  render(
    <ManualPortSettingView value={{ enabled: true, port: 41000 }} onChange={onChange} status="unknown" {...props} />,
  );
  return onChange;
};

const typePort = (text: string) => {
  const box = screen.getByRole("textbox");
  fireEvent.change(box, { target: { value: text } });
  fireEvent.blur(box);
  return box as HTMLInputElement;
};

describe("ManualPortSettingView", () => {
  afterEach(cleanup);

  it.each([
    ["open", "Port is accessible from the outside"],
    ["closed", "Port cannot be reached from the outside"],
    ["inUse", "Manual port set but in use"],
  ] as const)("says what the check found: %s", (status, text) => {
    view({ status });
    expect(screen.getByRole("img", { name: text })).toBeTruthy();
  });

  it("says nothing while nothing is known, or while it is off", () => {
    view({ status: "unknown" });
    view({ status: "open", value: { enabled: false, port: 41000 } });
    expect(screen.queryByRole("img")).toBeNull();
  });

  it("saves a port the game can use", () => {
    const onChange = view();
    typePort("2626");
    expect(onChange).toHaveBeenCalledWith({ enabled: true, port: 2626 });
  });

  it.each(["80", "70000", "abc", "", "26.5"])("puts the port back after %j", (text) => {
    const onChange = view();
    expect(typePort(text).value).toBe("41000");
    expect(onChange).not.toHaveBeenCalled();
  });

  it("switches with the port kept", () => {
    const onChange = view();
    fireEvent.click(screen.getByRole("checkbox"));
    expect(onChange).toHaveBeenCalledWith({ enabled: false, port: 41000 });
  });
});
