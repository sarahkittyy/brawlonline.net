import type { EmissaryState } from "@dolphin/emissary/types";
import { fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { LauncherUpdateButton } from "@/app/header/play_button/play_button";

import { useEmissary } from "./use_emissary";
import { useEmissaryUpdate } from "./use_emissary_update";

const { navigate, showError, installEmissary, playWith } = vi.hoisted(() => ({
  navigate: vi.fn(),
  showError: vi.fn(),
  installEmissary: vi.fn(async () => undefined),
  playWith: { value: "emissary" as "emissary" | "dolphin" },
}));

vi.mock("react-router-dom", () => ({ useNavigate: () => navigate }));
vi.mock("@/lib/hooks/use_toasts", () => ({ useToasts: () => ({ showError }) }));
vi.mock("@/lib/hooks/use_settings", () => ({ usePlayProjectPlusWith: () => [playWith.value] }));
vi.mock("./use_emissary", async () => {
  const { create } = await import("zustand");
  return {
    useEmissary: create<{ state: EmissaryState | null }>(() => ({ state: null })),
    installEmissary,
  };
});

const state = (over: Partial<EmissaryState> = {}): EmissaryState =>
  ({
    status: "updateAvailable",
    installed: { version: "v0.7.6", programBytes: 1, installedAt: "", playsOnline: true, brawlOnline: null },
    latest: { version: "v0.7.8" },
    upToDate: false,
    staged: null,
    job: null,
    running: false,
    error: null,
    ...over,
  } as EmissaryState);

const Status = () => {
  const update = useEmissaryUpdate();
  return update ? <LauncherUpdateButton {...update} /> : null;
};

describe("useEmissaryUpdate", () => {
  beforeEach(() => {
    navigate.mockClear();
    showError.mockClear();
    installEmissary.mockClear();
    playWith.value = "emissary";
  });

  it("offers a newer release, named Emissary, and downloads it on a click", () => {
    useEmissary.setState({ state: state() });
    const { container } = render(<Status />);
    expect(container.textContent).toBe("UpdateEmissary v0.7.6 → v0.7.8");
    fireEvent.click(container.querySelector("button")!);
    expect(installEmissary).toHaveBeenCalledTimes(1);
  });

  it("fills while the update downloads, and stays full while it unpacks", () => {
    useEmissary.setState({
      state: state({ status: "downloading", job: { kind: "update", phase: "download", current: 45, total: 100 } }),
    });
    const { container, rerender } = render(<Status />);
    expect(container.textContent).toBe("Update 45%Emissary v0.7.6 → v0.7.8");
    useEmissary.setState({
      state: state({ status: "downloading", job: { kind: "update", phase: "unpack", current: 0, total: 0 } }),
    });
    rerender(<Status />);
    expect(container.textContent).toBe("Update 100%Emissary v0.7.6 → v0.7.8");
  });

  it("opens Settings > Add-ons for a release downloaded while the game runs", () => {
    useEmissary.setState({ state: state({ status: "running", running: true, staged: "v0.7.8", upToDate: true }) });
    const { container } = render(<Status />);
    expect(container.textContent).toBe("UpdateEmissary v0.7.6 → v0.7.8");
    fireEvent.click(container.querySelector("button")!);
    expect(navigate).toHaveBeenCalledWith("/settings/addons");
    expect(installEmissary).not.toHaveBeenCalled();
  });

  it("shows nothing when up to date, not installed, or Play uses Dolphin", () => {
    useEmissary.setState({ state: state({ status: "ready", upToDate: true, latest: null }) });
    expect(render(<Status />).container.textContent).toBe("");
    useEmissary.setState({ state: state({ installed: null, status: "notInstalled" }) });
    expect(render(<Status />).container.textContent).toBe("");
    playWith.value = "dolphin";
    useEmissary.setState({ state: state() });
    expect(render(<Status />).container.textContent).toBe("");
  });
});
