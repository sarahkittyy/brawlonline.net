import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CharacterNameTooltip } from "./character_name_tooltip";
import { RowTooltip } from "./row_tooltip";

const shown = () => screen.queryAllByRole("tooltip").map((t) => t.textContent);

describe("CharacterNameTooltip", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });
  const row = (name?: string) =>
    render(
      <RowTooltip title="Watch this game." enterDelay={600}>
        <button>
          <CharacterNameTooltip name={name}>
            <img alt="icon" />
          </CharacterNameTooltip>
          <span>player</span>
        </button>
      </RowTooltip>,
    );
  const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

  it("shows in place of its row's tooltip", async () => {
    row("Cloud");
    fireEvent.mouseOver(screen.getByText("player"));
    await wait(700);
    expect(shown()).toEqual(["Watch this game."]);
    // Onto the icon: the row's closes and the character's name opens.
    fireEvent.pointerMove(screen.getByAltText("icon"));
    fireEvent.mouseOver(screen.getByAltText("icon"));
    await wait(500);
    expect(shown()).toEqual(["Cloud"]);
  });

  it("leaves the row's tooltip when the character has no name", async () => {
    row();
    fireEvent.mouseOver(screen.getByAltText("icon"));
    fireEvent.pointerMove(screen.getByAltText("icon"));
    await wait(1500);
    expect(shown()).toEqual(["Watch this game."]);
  });
});
