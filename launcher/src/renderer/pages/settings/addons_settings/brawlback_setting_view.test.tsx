import { TransitionWords } from "@dolphin/brawlback/transition_page";
import type { BrawlbackJoinedRoom, BrawlbackMatch, BrawlbackState } from "@dolphin/brawlback/types";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { BrawlbackMatchBox, BrawlbackRoomBox, QueueBoxView } from "@/app/shell/queue_box";
import { SocialMessages } from "@/components/social/social.messages";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { PlayButtonsView } from "@/pages/home/play_buttons/play_buttons_view";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";

import { PlayProjectPlusWithView } from "../game_settings/play_project_plus_with_view";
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
  rooms: null,
  room: null,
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
    hideOnHome: false,
    onHideOnHome: vi.fn(),
    latency: { delay: null, buffer: null, maxPing: 150 },
    onLatency: vi.fn(),
    ...over,
  };
  return { props, ...render(<BrawlbackSettingView {...props} />) };
};
const button = (container: HTMLElement, text: string) =>
  Array.from(container.querySelectorAll("button")).find((b) => b.textContent === text);
const buttons = (container: HTMLElement) => Array.from(container.querySelectorAll("button")).map((b) => b.textContent);

describe("BrawlbackSettingView", () => {
  afterEach(cleanup);

  it("shows no card where Brawlback has no release, or before main's state is read", () => {
    expect(view(state({ status: "unsupported" })).container.textContent).toBe("");
    expect(view(null).container.textContent).toBe("");
  });

  it("signed out: what it does and Connect account", () => {
    const { container, props, getByTestId } = view(state());
    expect(container.textContent).toBe(
      "BrawlbackUnranked also searches Brawlback · brawlback.ggHide Brawlback on homepageConnect account",
    );
    // Brawlback's mark is beside its name, once: not on the button under it too.
    expect(container.querySelectorAll("[data-testid=brawlback-mark]").length).toBe(1);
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

  it("the set-up: what runs on one line with its bytes, a bar and Cancel, as EmissaryRecomp's download", () => {
    const { container, props, getByTestId } = view(
      state({
        status: "needsCard",
        account,
        dolphin: { installed, latest: null },
        job: { kind: "card", phase: "download", current: 730_000_000, total: 1_900_000_000 },
      }),
    );
    expect(getByTestId("brawlback-installed").textContent).toBe("v1.0.0");
    expect(getByTestId("brawlback-job").textContent).toBe("SD card · Downloading 730 MB / 1.9 GBCancel");
    expect(buttons(container)).toEqual(["Disconnect", "Cancel"]);
    fireEvent.click(button(container, "Cancel")!);
    expect(props.onCancelJob).toHaveBeenCalledTimes(1);
  });

  it("names what each of the set-up's jobs is for where its own words don't", () => {
    const line = (job: NonNullable<BrawlbackState["job"]>) => {
      const text = view(state({ status: "needsDolphin", account, job })).getByTestId("brawlback-job").textContent;
      cleanup();
      return text;
    };
    expect(line({ kind: "dolphin", phase: "download", current: 41_000_000, total: 96_000_000 })).toBe(
      "Dolphin · Downloading 41 MB / 96 MBCancel",
    );
    expect(line({ kind: "dolphin", phase: "unpack", current: 0, total: 0 })).toBe("Dolphin · UnpackingCancel");
    // An update of an installed Brawlback: those two words, whatever it is doing.
    expect(line({ kind: "update", phase: "download", current: 9_000_000, total: 25_000_000 })).toBe(
      "Updating BrawlbackCancel",
    );
    expect(line({ kind: "update", phase: "unpack", current: 0, total: 0 })).toBe("Updating BrawlbackCancel");
    expect(line({ kind: "card", phase: "copy", current: 0, total: 0 })).toBe("SD card · Copying filesCancel");
    expect(line({ kind: "card", phase: "verify", current: 0, total: 0 })).toBe("SD card · Verifying Project+Cancel");
    expect(line({ kind: "disc", phase: "verify", current: 0, total: 0 })).toBe("Checking the disc…Cancel");
  });

  it("the set-up stopped by an error: its text and Retry, the one thing to do", () => {
    const { container, props, getByTestId } = view(
      state({ status: "needsDolphin", account, error: "Could not download Brawlback: HTTP 503" }),
    );
    expect(getByTestId("brawlback-installed").textContent).toBe("Not installed");
    expect(getByTestId("brawlback-error").textContent).toBe("Could not download Brawlback: HTTP 503");
    expect(buttons(container)).toEqual(["Disconnect", "Retry"]);
    fireEvent.click(getByTestId("brawlback-retry"));
    expect(props.onRetry).toHaveBeenCalledTimes(1);
  });

  it("the set-up after Cancel: Set up starts it again (nothing failed, so it is no Retry)", () => {
    const { container, props, getByTestId } = view(
      state({ status: "needsCard", account, dolphin: { installed, latest: null } }),
    );
    expect(buttons(container)).toEqual(["Disconnect", "Set up"]);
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
    expect(buttons(container)).toEqual(["Disconnect", "Choose disc image"]);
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
    expect(getByTestId("brawlback-note").textContent).toBe(
      "Your disc image is not one Brawlback's players use.52ce7160ced2505ad5e397477d0ea4fe",
    );
    // Another disc is the way on (its check follows by itself): no Retry beside it.
    expect(buttons(container)).toEqual(["Disconnect", "Choose disc image"]);
  });

  it("ready: the account with Disconnect, the installed release, the switch and Open folder", () => {
    const { container, props, getByTestId } = view(ready());
    expect(getByTestId("brawlback-account").textContent).toBe("SarahDisconnect");
    expect(getByTestId("brawlback-installed").textContent).toBe("v1.0.0");
    const toggle = getByTestId("brawlback-crossplay").querySelector("input") as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    fireEvent.click(toggle);
    expect(props.onCrossplay).toHaveBeenCalledWith(false);
    expect(buttons(container)).toEqual(["Disconnect", "Open folder"]);
    fireEvent.click(button(container, "Open folder")!);
    expect(props.onOpenFolder).toHaveBeenCalledTimes(1);
    fireEvent.click(button(container, "Disconnect")!);
    expect(props.onDisconnect).toHaveBeenCalledTimes(1);
  });

  it("keeps Remove for after Disconnect: a connected account's card has none", () => {
    expect(view(ready()).container.querySelector("[data-testid=brawlback-remove]")).toBeNull();
    cleanup();
    const setUp = view(state({ status: "needsCard", account, dolphin: { installed, latest: null } }));
    expect(setUp.container.querySelector("[data-testid=brawlback-remove]")).toBeNull();
  });

  it("switched off: the same card with the switch off", () => {
    const off = view(ready({ status: "off", enabled: false, connection: "off", online: null }));
    expect((off.getByTestId("brawlback-crossplay").querySelector("input") as HTMLInputElement).checked).toBe(false);
    expect(buttons(off.container)).toEqual(["Disconnect", "Open folder"]);
  });

  it("shows a failure of Brawlback's server in its own words", () => {
    const { getByTestId } = view(ready({ connection: "retrying", online: null, error: "Lost the connection." }));
    expect(getByTestId("brawlback-error").textContent).toBe("Lost the connection.");
  });

  it("has Hide Brawlback on homepage in every state, off by default, and it changes the setting", () => {
    for (const s of [state(), state({ status: "signingIn" }), ready(), ready({ status: "off", enabled: false })]) {
      const { getByTestId, props } = view(s);
      const input = getByTestId("brawlback-hide-home").querySelector("input") as HTMLInputElement;
      expect(getByTestId("brawlback-hide-home").textContent).toBe("Hide Brawlback on homepage");
      expect(input.checked).toBe(false);
      fireEvent.click(input);
      expect(props.onHideOnHome).toHaveBeenCalledWith(true);
      cleanup();
    }
    const { getByTestId } = view(ready(), { hideOnHome: true });
    expect((getByTestId("brawlback-hide-home").querySelector("input") as HTMLInputElement).checked).toBe(true);
  });

  it("flashes and is scrolled to while Home's Brawlback button brought the player here", () => {
    const scrolled = vi.fn();
    const scrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrolled;
    try {
      const { getByTestId, rerender, props } = view(state(), { flash: true });
      expect(getByTestId("brawlback-card").className).toMatch(/flash/);
      expect(scrolled).toHaveBeenCalledTimes(1);
      rerender(<BrawlbackSettingView {...props} flash={false} />);
      expect(getByTestId("brawlback-card").className).not.toMatch(/flash/);
      expect(scrolled).toHaveBeenCalledTimes(1);
    } finally {
      Element.prototype.scrollIntoView = scrollIntoView;
    }
  });
});

describe("BrawlbackSettingView while Brawlback is ahead of the launcher (outdated)", () => {
  afterEach(cleanup);
  const outdated = (over: Partial<BrawlbackState> = {}) =>
    ready({
      status: "outdated",
      connection: "off",
      online: null,
      error: "Unsupported launch ticket version 1",
      ...over,
    });

  it("keeps the account and Disconnect, and shows its Dolphin's own words and nothing of ours", () => {
    const { container, getByTestId } = view(outdated());
    expect(getByTestId("brawlback-card").getAttribute("data-status")).toBe("outdated");
    expect(getByTestId("brawlback-account").textContent).toBe("SarahDisconnect");
    // No sentence about updating our launcher (Sarah's board, 2026-12-01).
    expect(getByTestId("brawlback-note").textContent).toBe("Unsupported launch ticket version 1");
    expect(container.textContent).not.toContain("Update the launcher");
    // Its words show once: not as an error of the set-up.
    expect(container.querySelector("[data-testid=brawlback-error]")).toBeNull();
    expect(getByTestId("brawlback-installed").textContent).toBe("v1.0.0");
  });

  it("has no switch; Retry looks again", () => {
    const { container, props, getByTestId } = view(outdated());
    expect(container.querySelector("[data-testid=brawlback-crossplay]")).toBeNull();
    expect(buttons(container)).toEqual(["Disconnect", "Retry"]);
    fireEvent.click(getByTestId("brawlback-retry"));
    expect(props.onRetry).toHaveBeenCalledTimes(1);
  });

  it("says nothing of EmissaryRecomp: no match of Brawlback's is played then", () => {
    const { container } = view(outdated(), { emissary: true });
    expect(container.querySelector("[data-testid=brawlback-emissary-notice]")).toBeNull();
  });

  it("shows no note when its Dolphin gave no words", () => {
    expect(view(outdated({ error: null })).container.querySelector("[data-testid=brawlback-note]")).toBeNull();
  });
});

describe("Brawlback's mark around the launcher", () => {
  afterEach(cleanup);

  it("is Home's button beside Unranked, before the set-up too, and nowhere on Home where it can't be used", () => {
    const { rerender, container } = render(
      <PlayButtonsView brawlback={{ on: true, onChange: vi.fn() }} onPlay={vi.fn()} />,
    );
    expect(container.querySelectorAll("[data-testid=brawlback-mark]")).toHaveLength(1);
    expect(container.querySelector("[data-testid=brawlback-toggle] [data-testid=brawlback-mark]")).not.toBeNull();
    rerender(<PlayButtonsView brawlback={{ onSetUp: vi.fn() }} onPlay={vi.fn()} />);
    expect(container.querySelector("[data-testid=brawlback-toggle] [data-testid=brawlback-mark]")).not.toBeNull();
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

  it("is in the hand-over window with the sidebar box's own words", () => {
    expect(TransitionWords).toEqual({
      vs: SpectateMessages.vs(),
      and: SpectateMessages.and(),
      opening: ModsMessages.opening(),
      connecting: SocialMessages.connecting(),
    });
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

describe("EmissaryRecomp is not used for Brawlback's matches", () => {
  afterEach(cleanup);
  // Its two sentences are a line each, so its text runs them together.
  const SENTENCE = "Emissary does not support Brawlback.Dolphin will be used.";
  const notice = (container: HTMLElement) => container.querySelector("[data-testid=brawlback-emissary-notice]");

  it("says so on the card, in full and without a sign, while Play Project+ with says EmissaryRecomp", () => {
    const shown = notice(view(ready(), { emissary: true }).container);
    expect(shown?.textContent).toBe(SENTENCE);
    expect(shown?.querySelector("svg")).toBeNull();
    cleanup();
    // During the set-up too: Unranked will search Brawlback once it is done.
    expect(notice(view(state({ status: "needsCard", account }), { emissary: true }).container)).toBeTruthy();
  });

  it("says nothing with Dolphin picked, with the switch off, or without an account", () => {
    expect(notice(view(ready()).container)).toBeNull();
    cleanup();
    expect(notice(view(ready({ status: "off", enabled: false }), { emissary: true }).container)).toBeNull();
    cleanup();
    expect(notice(view(state(), { emissary: true }).container)).toBeNull();
    cleanup();
    expect(notice(view(state({ status: "signingIn" }), { emissary: true }).container)).toBeNull();
  });

  it("says so under EmissaryRecomp in Settings > Game's picker while it is the pick", () => {
    const picker = (value: "dolphin" | "emissary", brawlback: boolean) =>
      render(
        <PlayProjectPlusWithView
          value={value}
          emissary={null}
          brawlback={brawlback}
          onChange={vi.fn()}
          onSetUp={vi.fn()}
        />,
      );
    expect(notice(picker("emissary", true).container)?.textContent).toBe(SENTENCE);
    cleanup();
    expect(notice(picker("emissary", false).container)).toBeNull();
    cleanup();
    // Dolphin is the pick: the two don't meet.
    expect(notice(picker("dolphin", true).container)).toBeNull();
  });
});

describe("A Brawlback room in the sidebar", () => {
  afterEach(cleanup);

  it("shows the room's name and players under Brawlback's name; folded, the players", () => {
    const room: BrawlbackJoinedRoom = {
      id: "r1",
      name: "friday friendlies",
      game: "project-plus",
      gameName: "Project+",
      players: 2,
      maxPlayers: 4,
      locked: false,
      playable: "yes",
      members: [],
    };
    const { getByTestId, rerender } = render(<BrawlbackRoomBox room={room} />);
    expect(getByTestId("queue-box").getAttribute("data-state")).toBe("room");
    expect(getByTestId("queue-box").textContent).toBe("Brawlbackfriday friendlies2/4");
    expect(getByTestId("queue-box").querySelector("[data-testid=brawlback-mark]")).toBeTruthy();
    rerender(<BrawlbackRoomBox room={room} folded={true} />);
    expect(getByTestId("queue-box").textContent).toBe("2/4");
  });
});
