import type { BrawlbackMatch, BrawlbackState } from "@dolphin/brawlback/types";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { BrawlbackMatchBox, QueueBoxView } from "@/app/shell/queue_box";
import { PlayButtonsView } from "@/pages/home/play_buttons/play_buttons_view";

import type { BrawlbackSettingViewProps } from "./brawlback_setting_view";
import { BrawlbackSettingView } from "./brawlback_setting_view";

vi.mock("@/lib/social/use_room_list", () => ({ useRoomList: () => ({ uid: undefined, query: {} }) }));

const account = { id: "1", username: "sarah", displayName: "Sarah", avatarUrl: null };
const installed = { version: "v1.0.0", bytes: 247_000_000 };

const state = (over: Partial<BrawlbackState> = {}): BrawlbackState => ({
  status: "signedOut",
  folder: "C:\\netplay\\brawlback",
  account: null,
  dolphin: { installed: null, latest: { version: "v1.0.0", downloadBytes: 96_000_000 } },
  cardReady: false,
  cardBytes: 1_900_000_000,
  disc: { status: "unknown", md5: null },
  job: null,
  enabled: true,
  connection: "off",
  online: null,
  queue: "idle",
  match: null,
  error: null,
  ...over,
});
const ready = (over: Partial<BrawlbackState> = {}) =>
  state({
    status: "ready",
    account,
    dolphin: { installed, latest: null },
    cardReady: true,
    cardBytes: 0,
    disc: { status: "listed", md5: "d1" },
    connection: "online",
    online: 37,
    ...over,
  });

const view = (s: BrawlbackState | null, over: Partial<BrawlbackSettingViewProps> = {}) => {
  const props: BrawlbackSettingViewProps = {
    state: s,
    crossplay: s?.enabled ?? true,
    onConnect: vi.fn(),
    onCancelConnect: vi.fn(),
    onDisconnect: vi.fn(),
    onRetry: vi.fn(),
    onCancelJob: vi.fn(),
    onRemove: vi.fn(),
    onOpenFolder: vi.fn(),
    onOpenSite: vi.fn(),
    onChooseDisc: vi.fn(),
    onCrossplay: vi.fn(),
    ...over,
  };
  return { props, ...render(<BrawlbackSettingView {...props} />) };
};
const button = (container: HTMLElement, text: string) =>
  Array.from(container.querySelectorAll("button")).find((b) => b.textContent === text);
const stepStates = (container: HTMLElement) =>
  Array.from(container.querySelectorAll("[data-step]")).map((el) => el.getAttribute("data-state"));

describe("BrawlbackSettingView", () => {
  afterEach(cleanup);

  it("shows no card where Brawlback has no release, or before main's state is read", () => {
    expect(view(state({ status: "unsupported" })).container.textContent).toBe("");
    expect(view(null).container.textContent).toBe("");
  });

  it("signed out: what it does and Connect account", () => {
    const { container, props, getByTestId } = view(state());
    expect(container.textContent).toBe("BrawlbackUnranked also searches Brawlback · brawlback.ggConnect account");
    fireEvent.click(getByTestId("brawlback-connect"));
    expect(props.onConnect).toHaveBeenCalledTimes(1);
    expect(container.querySelector("[data-testid=brawlback-remove]")).toBeNull();
  });

  it("signed out with its downloads kept: Remove is there", () => {
    const { getByTestId, props } = view(state({ dolphin: { installed, latest: null }, cardReady: true }));
    fireEvent.click(getByTestId("brawlback-remove"));
    expect(props.onRemove).toHaveBeenCalledTimes(1);
  });

  it("signing in: Connect account waits, Cancel stops it", () => {
    const { container, props, getByTestId } = view(state({ status: "signingIn" }));
    expect((getByTestId("brawlback-connect") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(button(container, "Cancel")!);
    expect(props.onCancelConnect).toHaveBeenCalledTimes(1);
  });

  it("the set-up: one row of three steps, the job's bytes and Cancel", () => {
    const { container, props, getByTestId } = view(
      state({
        status: "needsCard",
        account,
        dolphin: { installed, latest: null },
        job: { kind: "card", phase: "download", current: 730_000_000, total: 1_900_000_000 },
      }),
    );
    expect(getByTestId("brawlback-steps").textContent).toBe("DolphinSD cardDisc image");
    expect(stepStates(container)).toEqual(["done", "running", "pending"]);
    expect(getByTestId("brawlback-job").textContent).toBe("Downloading 730 MB / 1.9 GBCancel");
    fireEvent.click(button(container, "Cancel")!);
    expect(props.onCancelJob).toHaveBeenCalledTimes(1);
    expect(container.querySelector("[data-testid=brawlback-retry]")).toBeNull();
  });

  it("the set-up stopped by an error: its text and Retry", () => {
    const { container, props, getByTestId } = view(
      state({ status: "needsDolphin", account, error: "Could not download Brawlback: HTTP 503" }),
    );
    expect(stepStates(container)).toEqual(["failed", "pending", "pending"]);
    expect(getByTestId("brawlback-error").textContent).toBe("Could not download Brawlback: HTTP 503");
    fireEvent.click(getByTestId("brawlback-retry"));
    expect(props.onRetry).toHaveBeenCalledTimes(1);
  });

  it("no disc image: EmissaryRecomp's words for it and Choose disc image", () => {
    const { container, props, getByTestId } = view(
      state({
        status: "needsDisc",
        account,
        dolphin: { installed, latest: null },
        cardReady: true,
        disc: { status: "none", md5: null },
      }),
    );
    expect(getByTestId("brawlback-note").textContent).toBe(
      "Needs your Brawl disc image: choose it in Settings > Game first.",
    );
    fireEvent.click(button(container, "Choose disc image")!);
    expect(props.onChooseDisc).toHaveBeenCalledTimes(1);
  });

  it("a disc Brawlback does not pair: the sentence and the disc's MD5", () => {
    const { container, getByTestId } = view(
      state({
        status: "discUnlisted",
        account,
        dolphin: { installed, latest: null },
        cardReady: true,
        disc: { status: "unlisted", md5: "52ce7160ced2505ad5e397477d0ea4fe" },
      }),
    );
    expect(stepStates(container)).toEqual(["done", "done", "failed"]);
    expect(getByTestId("brawlback-note").textContent).toBe(
      "Your disc image is not one Brawlback's players use.52ce7160ced2505ad5e397477d0ea4fe",
    );
    expect(button(container, "Choose disc image")).toBeTruthy();
    expect(button(container, "Retry")).toBeTruthy();
  });

  it("ready: the account, the players online, the switch, Disconnect, Remove and the installed Dolphin", () => {
    const { container, props, getByTestId } = view(ready());
    expect(getByTestId("brawlback-account").textContent).toBe("Sarah37 onlineDisconnect");
    expect(getByTestId("brawlback-installed").textContent).toBe("Dolphin v1.0.0");
    expect(container.querySelector("[data-testid=brawlback-steps]")).toBeNull();
    const toggle = getByTestId("brawlback-crossplay").querySelector("input") as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    fireEvent.click(toggle);
    expect(props.onCrossplay).toHaveBeenCalledWith(false);
    fireEvent.click(button(container, "Disconnect")!);
    expect(props.onDisconnect).toHaveBeenCalledTimes(1);
    fireEvent.click(getByTestId("brawlback-remove"));
    expect(props.onRemove).toHaveBeenCalledTimes(1);
  });

  it("ready: the link to Brawlback's server while it connects, and nothing while off", () => {
    expect(
      view(ready({ connection: "connecting", online: null })).getByTestId("brawlback-connection").textContent,
    ).toBe("Connecting...");
    cleanup();
    expect(view(ready({ connection: "retrying", online: null })).getByTestId("brawlback-connection").textContent).toBe(
      "Reconnecting…",
    );
    cleanup();
    const off = view(ready({ status: "off", enabled: false, connection: "off", online: null }));
    expect(off.container.querySelector("[data-testid=brawlback-connection]")).toBeNull();
    expect((off.getByTestId("brawlback-crossplay").querySelector("input") as HTMLInputElement).checked).toBe(false);
  });
});

describe("Brawlback's mark around the launcher", () => {
  afterEach(cleanup);

  it("is on the Unranked button only, and only when crossplay is ready", () => {
    const { getByTestId, rerender, container } = render(<PlayButtonsView brawlback={true} onPlay={vi.fn()} />);
    expect(getByTestId("play-unranked").querySelector("[data-testid=brawlback-mark]")).toBeTruthy();
    expect(container.querySelectorAll("[data-testid=brawlback-mark]").length).toBe(1);
    rerender(<PlayButtonsView onPlay={vi.fn()} />);
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeNull();
  });

  it("is after the search's line while the search also runs on Brawlback", () => {
    const queue = { state: "searching", mode: "unranked", since: new Date().toISOString() } as const;
    const { container, rerender } = render(<QueueBoxView queue={queue} eta={28} brawlback={true} />);
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeTruthy();
    rerender(<QueueBoxView queue={queue} eta={28} />);
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeNull();
  });

  it("heads a Brawlback match in the sidebar: starting, then playing", () => {
    const match: BrawlbackMatch = { id: "m", opponents: ["Zigs", "Kim"], phase: "connecting" };
    const { getByTestId, rerender } = render(<BrawlbackMatchBox match={match} />);
    expect(getByTestId("queue-box").getAttribute("data-state")).toBe("starting");
    expect(getByTestId("queue-box").textContent).toBe("Brawlbackvs Zigs & KimConnecting...");
    rerender(<BrawlbackMatchBox match={{ ...match, phase: "playing" }} />);
    expect(getByTestId("queue-box").getAttribute("data-state")).toBe("playing");
    expect(getByTestId("queue-box").textContent).toBe("Brawlbackvs Zigs & Kim");
  });
});
