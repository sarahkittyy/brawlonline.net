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
    expect(onPlay.mock.calls.map((c) => c[0])).toEqual(["ranked", "unranked", "twos"]);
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

  it("has no Play 2v2 for a game without the 2v2 queue (Cobalt, REX)", () => {
    const { container, queryByTestId } = render(<PlayButtonsView twos={false} twosQueue={2} onPlay={vi.fn()} />);
    expect(queryByTestId("play-twos")).toBeNull();
    expect(queryByTestId("play-twos-count")).toBeNull();
    expect(container.textContent).toBe("Play unrankedPlay ranked");
  });

  it("waits while a Play is handed to the game", () => {
    const onPlay = vi.fn();
    const { getByTestId } = render(<PlayButtonsView starting="unranked" onPlay={onPlay} />);
    expect((getByTestId("play-unranked") as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId("play-ranked") as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId("play-twos") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("PlayButtonsView with several games ticked", () => {
  afterEach(cleanup);

  const art = (key: string) => <i data-art={key} />;
  const row = (players: Record<string, number | undefined>) =>
    Object.entries(players).map(([key, n]) => ({ key, art: art(key), players: n }));
  const badges = (el: HTMLElement) =>
    Array.from(el.querySelectorAll("[data-game]")).map((p) => `${p.getAttribute("data-game")}:${p.textContent}`);

  it("keeps Project+'s ETA while it is ticked, the other games' players as badges on their pictures, none at 0", () => {
    const { getByTestId } = render(
      <PlayButtonsView
        etas={{ unranked: 28, ranked: 105 }}
        games={{
          unranked: row({ pplus: undefined, vbrawl: 3, rex: 2 }),
          ranked: row({ pplus: undefined, vbrawl: 0, rex: 1 }),
          twos: row({ pplus: undefined, vbrawl: 0 }),
        }}
        twosQueue={2}
        twosPlaying={8}
        onPlay={vi.fn()}
      />,
    );
    expect(getByTestId("play-unranked-eta").textContent).toBe("0:28");
    expect(badges(getByTestId("play-unranked-games"))).toEqual(["pplus:", "vbrawl:3", "rex:2"]);
    expect(getByTestId("play-ranked-eta").textContent).toBe("1:45");
    expect(badges(getByTestId("play-ranked-games"))).toEqual(["pplus:", "vbrawl:", "rex:1"]);
    // 2v2: Project+'s counts, and the others' badges.
    expect(getByTestId("play-twos-count").textContent).toBe("2 in queue · 8 in game");
    expect(badges(getByTestId("play-twos-games"))).toEqual(["pplus:", "vbrawl:"]);
  });

  it("has no ETA without Project+, only the games' badges, and 2v2 every game's players together", () => {
    const { getByTestId, queryByTestId } = render(
      <PlayButtonsView
        etas={{ unranked: 28, ranked: 105 }}
        games={{ unranked: row({ vbrawl: 3, rex: 0 }), ranked: row({ vbrawl: 0, rex: 1 }) }}
        noEta={{ unranked: true, ranked: true }}
        twosCount={4}
        onPlay={vi.fn()}
      />,
    );
    expect(queryByTestId("play-unranked-eta")).toBeNull();
    expect(queryByTestId("play-ranked-eta")).toBeNull();
    expect(badges(getByTestId("play-unranked-games"))).toEqual(["vbrawl:3", "rex:"]);
    expect(badges(getByTestId("play-ranked-games"))).toEqual(["vbrawl:", "rex:1"]);
    expect(getByTestId("play-twos-count").textContent).toBe("4 in game");
    expect(queryByTestId("play-twos-games")).toBeNull();
  });

  it("dims the picture of a game Play leaves out while it downloads, and still plays the row", () => {
    const onPlay = vi.fn();
    const { getByTestId } = render(
      <PlayButtonsView
        games={{
          ranked: [
            { key: "vbrawl", art: art("vbrawl") },
            { key: "cobalt", art: art("cobalt"), out: true },
          ],
        }}
        blocked={{ ranked: false }}
        noEta={{ ranked: true }}
        onPlay={onPlay}
      />,
    );
    const out = Array.from(getByTestId("play-ranked-games").querySelectorAll("[data-out]"));
    expect(out.map((p) => p.getAttribute("data-game"))).toEqual(["cobalt"]);
    fireEvent.click(getByTestId("play-ranked"));
    expect(onPlay).toHaveBeenCalledWith("ranked", expect.anything());
  });

  it("says a lone game's players in a match beside Unranked and Ranked, 2v2 its counts, with no pictures", () => {
    const { container, getByTestId, queryByTestId } = render(
      <PlayButtonsView
        etas={{ unranked: 28, ranked: 105 }}
        games={{}}
        inGame={{ unranked: 4, ranked: 2 }}
        noEta={{ unranked: true, ranked: true }}
        twosQueue={1}
        twosPlaying={6}
        onPlay={vi.fn()}
      />,
    );
    expect(getByTestId("play-unranked-count").textContent).toBe("4 in game");
    expect(getByTestId("play-ranked-count").textContent).toBe("2 in game");
    expect(getByTestId("play-twos-count").textContent).toBe("1 in queue · 6 in game");
    expect(queryByTestId("play-unranked-eta")).toBeNull();
    expect(queryByTestId("play-ranked-eta")).toBeNull();
    expect(container.querySelector("[data-game]")).toBeNull();
  });

  it("keeps a lone game's count's space while mm's counts are unknown", () => {
    const { getByTestId } = render(
      <PlayButtonsView games={{}} inGame={{ unranked: null }} noEta={{ unranked: true }} onPlay={vi.fn()} />,
    );
    expect(getByTestId("play-unranked-count").style.visibility).toBe("hidden");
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

  it("says Updating Brawlback, and nothing else, while a newer release is installed", () => {
    const { container, getByTestId } = render(
      <PlayButtonsView brawlback={{ on: true, updating: true, onChange: vi.fn() }} onPlay={vi.fn()} />,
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
