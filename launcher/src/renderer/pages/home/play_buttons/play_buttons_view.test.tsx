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

  it("shows nothing of Brawlback unless told: no choice, no mark, no words", () => {
    const { container } = render(<PlayButtonsView etas={{ unranked: 28, ranked: null }} onPlay={vi.fn()} />);
    expect(container.querySelector("[data-testid=brawlback-queue-choice]")).toBeNull();
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeNull();
    expect(container.textContent).not.toContain("Brawlback");
  });

  it("shows where Unranked searches by the two names, the chosen side checked", () => {
    const onChange = vi.fn();
    const { container, getByTestId, rerender } = render(
      <PlayButtonsView queueChoice={{ both: true, onChange }} onPlay={vi.fn()} />,
    );
    expect(getByTestId("brawlback-queue-choice").getAttribute("data-choice")).toBe("both");
    // Ours on the left, both on the right (the add-on's side, as EmissaryRecomp's bar): the names and nothing else.
    expect(getByTestId("brawlback-queue-choice").textContent).toBe("Brawl OnlineBrawl Online + Brawlback");
    expect(getByTestId("brawlback-queue-both").textContent).toBe("Brawl Online + Brawlback");
    expect(getByTestId("brawlback-queue-ours").textContent).toBe("Brawl Online");
    expect(getByTestId("brawlback-queue-choice").querySelector("svg, img")).toBeNull();
    // The choice says it: the Unranked button itself carries no mark.
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeNull();
    expect(getByTestId("play-unranked").textContent).toBe("Play unranked");
    expect(getByTestId("brawlback-queue-both").getAttribute("aria-checked")).toBe("true");
    expect(getByTestId("brawlback-queue-ours").getAttribute("aria-checked")).toBe("false");
    // The chosen side does nothing; the other one changes the setting.
    fireEvent.click(getByTestId("brawlback-queue-both"));
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.click(getByTestId("brawlback-queue-ours"));
    expect(onChange).toHaveBeenCalledWith(false);

    rerender(<PlayButtonsView queueChoice={{ both: false, onChange }} onPlay={vi.fn()} />);
    expect(getByTestId("brawlback-queue-choice").getAttribute("data-choice")).toBe("ours");
    expect(getByTestId("brawlback-queue-ours").getAttribute("aria-checked")).toBe("true");
    fireEvent.click(getByTestId("brawlback-queue-both"));
    expect(onChange).toHaveBeenLastCalledWith(true);
  });

  it("says that EmissaryRecomp is not used only while the choice is both", () => {
    const choice = (both: boolean, emissary: boolean) => ({ both, emissary, onChange: vi.fn() });
    const { container, rerender } = render(<PlayButtonsView queueChoice={choice(true, true)} onPlay={vi.fn()} />);
    const notice = () => container.querySelector("[data-testid=brawlback-emissary-notice]");
    // In full, not in a tooltip, and the sentence alone (no sign before it).
    expect(notice()?.textContent).toBe("Brawlback matches are played in Brawlback's Dolphin, not EmissaryRecomp.");
    expect(notice()?.querySelector("svg")).toBeNull();
    // Brawl Online only: nothing of it.
    rerender(<PlayButtonsView queueChoice={choice(false, true)} onPlay={vi.fn()} />);
    expect(notice()).toBeNull();
    rerender(<PlayButtonsView queueChoice={choice(true, false)} onPlay={vi.fn()} />);
    expect(notice()).toBeNull();
  });

  it("can't be changed while a Play is handed to the game", () => {
    const onChange = vi.fn();
    const { getByTestId } = render(
      <PlayButtonsView starting="ranked" queueChoice={{ both: true, onChange }} onPlay={vi.fn()} />,
    );
    expect((getByTestId("brawlback-queue-ours") as HTMLButtonElement).disabled).toBe(true);
  });
});
