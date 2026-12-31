import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { GamePickMenu } from "./game_pick_menu";
import { PlayPageMessages } from "./play_page.messages";

afterEach(cleanup);

const items = [
  { key: "pplus", label: "Project+", art: <span /> },
  { key: "rex", label: "REX", art: <span /> },
];

describe("GamePickMenu", () => {
  it("ends Launch's menu with a separator and the training room footnote, which picks nothing", () => {
    const onPick = vi.fn();
    const anchor = document.createElement("button");
    document.body.appendChild(anchor);
    const { getByTestId } = render(
      <GamePickMenu
        anchor={anchor}
        items={items}
        picked="pplus"
        onPick={onPick}
        onClose={() => undefined}
        footnote={PlayPageMessages.launchGameTraining()}
      />,
    );
    const note = getByTestId("game-pick-footnote");
    expect(note.textContent).toBe("This game is used for the pre-matchmaking training room.");
    expect(note.previousElementSibling?.tagName).toBe("HR");
    expect(note.previousElementSibling?.previousElementSibling).toBe(getByTestId("game-pick-rex"));
    fireEvent.click(note);
    expect(onPick).not.toHaveBeenCalled();
    anchor.remove();
  });

  it("shows who plays a game not on this computer, with its download mark", () => {
    const anchor = document.createElement("button");
    document.body.appendChild(anchor);
    const { getByTestId } = render(
      <GamePickMenu
        anchor={anchor}
        items={[items[0], { ...items[1], players: 7, download: true }]}
        picked="pplus"
        onPick={() => undefined}
        onClose={() => undefined}
      />,
    );
    const rex = getByTestId("game-pick-rex");
    expect(rex.textContent).toBe("REX7");
    expect(rex.querySelector('[data-testid="DownloadRoundedIcon"]')).toBeTruthy();
    anchor.remove();
  });

  it("has no separator or footnote without one (Create room's menu)", () => {
    const anchor = document.createElement("button");
    document.body.appendChild(anchor);
    const { queryByTestId, getByTestId } = render(
      <GamePickMenu anchor={anchor} items={items} picked="rex" onPick={() => undefined} onClose={() => undefined} />,
    );
    expect(queryByTestId("game-pick-footnote")).toBeNull();
    expect(getByTestId("game-pick-rex").nextElementSibling).toBeNull();
    anchor.remove();
  });
});
