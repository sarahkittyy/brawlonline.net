import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { PlayButtonsView } from "./play_buttons_view";

describe("PlayButtonsView", () => {
  afterEach(cleanup);

  it("plays the clicked queue and shows counts beside Play 2v2 only", () => {
    const onPlay = vi.fn();
    const { container, getByTestId } = render(<PlayButtonsView twosQueue={2} twosPlaying={8} onPlay={onPlay} />);
    fireEvent.click(getByTestId("play-ranked"));
    fireEvent.click(getByTestId("play-unranked"));
    fireEvent.click(getByTestId("play-twos"));
    expect(onPlay.mock.calls).toEqual([["ranked"], ["unranked"], ["twos"]]);
    expect(getByTestId("play-twos-count").textContent).toBe("2 in queue · 8 in game");
    expect(container.textContent).toBe("Play unrankedPlay rankedPlay 2v22 in queue · 8 in game");
  });

  it("shows each search's ETA beside Unranked and Ranked, 10+ min when there is none", () => {
    const { getByTestId } = render(<PlayButtonsView etas={{ unranked: 28, ranked: null }} onPlay={vi.fn()} />);
    expect(getByTestId("play-unranked-eta").textContent).toBe("0:28");
    expect(getByTestId("play-ranked-eta").textContent).toBe("10+ min");
    expect(getByTestId("play-unranked-eta").getAttribute("aria-label")).toBe("Estimated queue time");
  });

  it("hides the ETAs while they are unknown", () => {
    const { getByTestId } = render(<PlayButtonsView onPlay={vi.fn()} />);
    expect(getByTestId("play-unranked-eta").style.visibility).toBe("hidden");
  });

  it("shows only 2v2's queue when the server does not send the players in game", () => {
    const { getByTestId } = render(<PlayButtonsView twosQueue={3} onPlay={vi.fn()} />);
    expect(getByTestId("play-twos-count").textContent).toBe("3 in queue");
  });

  it("hides 2v2's counts while they are unknown", () => {
    const { getByTestId } = render(<PlayButtonsView onPlay={vi.fn()} />);
    expect(getByTestId("play-twos-count").style.visibility).toBe("hidden");
  });

  it("waits while a Play is handed to the game", () => {
    const onPlay = vi.fn();
    const { getByTestId } = render(<PlayButtonsView starting="unranked" onPlay={onPlay} />);
    expect((getByTestId("play-unranked") as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId("play-ranked") as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId("play-twos") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("PlayButtonsView with Brawlback crossplay", () => {
  afterEach(cleanup);

  it("shows nothing of Brawlback unless told: no button, no mark, no words", () => {
    const { container } = render(<PlayButtonsView etas={{ unranked: 28, ranked: null }} onPlay={vi.fn()} />);
    expect(container.querySelector("[data-testid=brawlback-toggle]")).toBeNull();
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeNull();
    expect(container.textContent).not.toContain("Brawlback");
  });

  it("has Brawlback's logo as a button of its own beside Unranked's, pressed while Unranked searches it too", () => {
    const onChange = vi.fn();
    const { container, getByTestId, rerender } = render(
      <PlayButtonsView etas={{ unranked: 28, ranked: null }} brawlback={{ on: true, onChange }} onPlay={vi.fn()} />,
    );
    const toggle = () => getByTestId("brawlback-toggle");
    // The logo and nothing else: no words on Home, its name for a screen reader.
    expect(toggle().querySelector("[data-testid=brawlback-mark]")).not.toBeNull();
    expect(toggle().textContent).toBe("");
    expect(toggle().getAttribute("aria-label")).toBe("Brawlback");
    expect(toggle().getAttribute("aria-pressed")).toBe("true");
    // In Unranked's own row, after its ETA; the Unranked button itself is as it was.
    expect(getByTestId("play-unranked-eta").parentElement).toBe(toggle().closest("span[class]")?.parentElement);
    expect(getByTestId("play-unranked").textContent).toBe("Play unranked");
    expect(container.textContent).not.toContain("Brawlback");
    fireEvent.click(toggle());
    expect(onChange).toHaveBeenCalledWith(false);

    // Off: not pressed (the styles cross it out), and a click turns it on.
    rerender(<PlayButtonsView brawlback={{ on: false, onChange }} onPlay={vi.fn()} />);
    expect(toggle().getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(toggle());
    expect(onChange).toHaveBeenLastCalledWith(true);
  });

  it("says that Emissary does not support Brawlback only while EmissaryRecomp is picked and the button is on", () => {
    const brawlback = (on: boolean, emissary: boolean) => ({ on, emissary, onChange: vi.fn() });
    const { container, rerender } = render(<PlayButtonsView brawlback={brawlback(true, true)} onPlay={vi.fn()} />);
    const notice = () => container.querySelector("[data-testid=brawlback-emissary-notice]");
    // In full, not in a tooltip, and the sentence alone (no sign before it).
    // Two lines, a sentence each.
    expect(Array.from(notice()?.children ?? [], (line) => line.textContent)).toEqual([
      "Emissary does not support Brawlback.",
      "Dolphin will be used.",
    ]);
    expect(notice()?.querySelector("svg")).toBeNull();
    // Off: nothing of it.
    rerender(<PlayButtonsView brawlback={brawlback(false, true)} onPlay={vi.fn()} />);
    expect(notice()).toBeNull();
    // Dolphin picked: nothing of it.
    rerender(<PlayButtonsView brawlback={brawlback(true, false)} onPlay={vi.fn()} />);
    expect(notice()).toBeNull();
  });

  it("says Updating Brawlback, and nothing else, while a newer release is installed", () => {
    const { container, getByTestId } = render(
      <PlayButtonsView brawlback={{ on: true, emissary: true, updating: true, onChange: vi.fn() }} onPlay={vi.fn()} />,
    );
    expect(getByTestId("brawlback-updating").textContent).toBe("Updating Brawlback");
    expect(container.querySelector("[data-testid=brawlback-emissary-notice]")).toBeNull();
    expect(getByTestId("brawlback-toggle")).not.toBeNull();
  });

  it("is crossed out before Brawlback is set up, and a click goes to its card instead of changing anything", () => {
    const onSetUp = vi.fn();
    const { container, getByTestId } = render(
      <PlayButtonsView etas={{ unranked: 28, ranked: null }} brawlback={{ onSetUp }} onPlay={vi.fn()} />,
    );
    const toggle = getByTestId("brawlback-toggle");
    expect(toggle.querySelector("[data-testid=brawlback-mark]")).not.toBeNull();
    expect(toggle.getAttribute("aria-label")).toBe("Brawlback");
    // Not a switch yet: no pressed state, crossed out by its class.
    expect(toggle.hasAttribute("aria-pressed")).toBe(false);
    expect(toggle.className).toMatch(/off/);
    expect(getByTestId("play-unranked-eta").parentElement).toBe(toggle.closest("span[class]")?.parentElement);
    expect(container.textContent).not.toContain("Brawlback");
    fireEvent.click(toggle);
    expect(onSetUp).toHaveBeenCalledTimes(1);
  });

  it("can't be changed while a Play is handed to the game", () => {
    const onChange = vi.fn();
    const { getByTestId } = render(
      <PlayButtonsView starting="ranked" brawlback={{ on: true, onChange }} onPlay={vi.fn()} />,
    );
    expect((getByTestId("brawlback-toggle") as HTMLButtonElement).disabled).toBe(true);
  });
});
