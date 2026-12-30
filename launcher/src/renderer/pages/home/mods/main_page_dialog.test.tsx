import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { GameItem } from "./game_items";
import { MainPageDialog } from "./main_page_dialog";

const rex = { key: "catalog:rex", name: "REX", pplus: false } as GameItem;

const open = () => {
  const onAnswer = vi.fn();
  render(<MainPageDialog item={rex} coversUrl={null} onAnswer={onAnswer} onClose={vi.fn()} />);
  return onAnswer;
};

describe("Create room of a main page game, on the Games page", () => {
  it("answers Yes and No, without hiding itself", () => {
    const onAnswer = open();
    fireEvent.click(screen.getByRole("button", { name: "Yes" }));
    expect(onAnswer).toHaveBeenLastCalledWith(true, false);
    fireEvent.click(screen.getByRole("button", { name: "No" }));
    expect(onAnswer).toHaveBeenLastCalledWith(false, false);
  });

  it("is hidden from then on with Don't show this again", () => {
    const onAnswer = open();
    fireEvent.click(screen.getByLabelText("Don't show this again"));
    fireEvent.click(screen.getByRole("button", { name: "Yes" }));
    expect(onAnswer).toHaveBeenLastCalledWith(true, true);
  });

  it("shows Create room as a picture: nothing of it can be clicked by name", () => {
    open();
    expect(screen.getByText("Create room")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Create room" })).toBeNull();
  });
});
