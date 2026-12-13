import type { Ruleset } from "@common/rulesets";
import { defaultRuleset, newRuleset } from "@common/rulesets";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it } from "vitest";

import { RulesetEditor } from "./ruleset_editor";

let latest: Ruleset = defaultRuleset();

const Editor = ({ start }: { start: Ruleset }) => {
  const [r, setR] = useState(start);
  latest = r;
  return (
    <RulesetEditor
      value={r}
      onChange={(n) => {
        latest = n;
        setR(n);
      }}
    />
  );
};

describe("the ruleset editor's tabs", () => {
  afterEach(cleanup);

  it("shows the stages first, then items and special as tabs", () => {
    render(<Editor start={defaultRuleset()} />);
    expect(screen.getByText("Stage hazards (default)")).toBeTruthy();
    expect(screen.queryByTestId("special-section")).toBeNull();
    fireEvent.click(screen.getByTestId("ruleset-tab-items"));
    expect(screen.getByTestId("items-section")).toBeTruthy();
    expect(screen.queryByTestId("items-toggle")).toBeNull(); // open, without its own header
    fireEvent.click(screen.getByTestId("ruleset-tab-special"));
    expect(screen.getByTestId("special-section")).toBeTruthy();
    expect(screen.queryByText("Stage hazards (default)")).toBeNull();
  });

  it("turns special rows on and off, with the stamina type under stamina", () => {
    render(<Editor start={defaultRuleset()} />);
    fireEvent.click(screen.getByTestId("ruleset-tab-special"));
    const row = (key: string) => screen.getByTestId("special-section").querySelector(`[data-special="${key}"]`)!;
    const press = (key: string, label: string) =>
      fireEvent.click(Array.from(row(key).querySelectorAll("button")).find((b) => b.textContent === label)!);
    expect(screen.queryByText("Stamina type")).toBeNull();
    press("stamina", "Stamina");
    press("other", "All-Star");
    expect(latest.rules.special).toEqual({ stamina: "stamina", other: "all-star" });
    expect(screen.getByText(/Fight with a different character per stock!/)).toBeTruthy();
    expect(screen.getByText("Set knockback with blastzones.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "3" }));
    expect(latest.rules.staminaType).toBe(3);
    // The type's own description (P+'s footer line) under the label.
    expect(screen.getByText("Normal knockback without blastzones.")).toBeTruthy();
    expect(screen.queryByText("Set knockback with blastzones.")).toBeNull();
    // Off again: the row is left out and the stamina type goes back to 1.
    press("stamina", "Off");
    expect(latest.rules.special).toEqual({ other: "all-star" });
    expect(latest.rules.staminaType).toBe(1);
    expect(screen.queryByText("Stamina type")).toBeNull();
  });

  it("makes stock control frame control with regen, in any style, and off with stamina", () => {
    const timed = defaultRuleset();
    timed.rules = { ...timed.rules, style: "time", timeMinutes: 2 };
    render(<Editor start={timed} />);
    const control = () => screen.getByText(/^(Stock|Frame) control$/).closest("div")!.parentElement!;
    expect(control().querySelector("input")!.disabled).toBe(true);
    fireEvent.click(screen.getByTestId("ruleset-tab-special"));
    fireEvent.click(
      Array.from(screen.getByTestId("special-section").querySelectorAll('[data-special="attack"] button')).find(
        (b) => b.textContent === "Regen",
      )!,
    );
    expect(screen.getByText("Frame control")).toBeTruthy();
    expect(control().querySelector("input")!.disabled).toBe(false);
  });

  it("shows a vBrawl ruleset Brawl's own Special Brawl: its words, no stamina type, no frame control", () => {
    const vb = newRuleset("vbrawl-v4");
    vb.rules = { ...vb.rules, style: "time", timeMinutes: 2 };
    render(<Editor start={vb} />);
    fireEvent.click(screen.getByTestId("ruleset-tab-special"));
    const section = screen.getByTestId("special-section");
    const button = (row: string, text: string) =>
      Array.from(section.querySelectorAll(`[data-special="${row}"] button`)).find((b) => b.textContent === text);
    expect(button("attack", "Regen")).toBeUndefined();
    fireEvent.click(button("attack", "Bunny")!);
    fireEvent.click(button("other", "Angled")!);
    fireEvent.click(button("stamina", "Stamina")!);
    expect(screen.getByText("Head")).toBeTruthy();
    expect(screen.getByText("Fight with the camera tilted at a slight angle.")).toBeTruthy();
    expect(screen.queryByText("Stamina type")).toBeNull();
    expect(screen.queryByText("Frame control")).toBeNull();
  });

  it("shows no hazard switch for a game whose stages always play their hazards (REX)", () => {
    render(<Editor start={newRuleset("rex-0.5")} />);
    expect(screen.queryByText("Stage hazards (default)")).toBeNull();
    expect(screen.getByTestId("stages-section").querySelector("[data-hazards]")).toBeNull();
  });

  it("shows Brawl's score display and damage gauge for a game without auto L-cancel (Combo Mode, vBrawl)", () => {
    render(<Editor start={newRuleset("combo-1.2.1")} />);
    expect(screen.queryByText("Auto L-cancel")).toBeNull();
    expect(screen.queryByText("Input assist (3-frame buffer)")).toBeNull();
    expect(screen.getByText("Score display")).toBeTruthy();
    expect(screen.getByText("Damage gauge")).toBeTruthy();
    cleanup();
    render(<Editor start={newRuleset("cobalt-1.35")} />);
    expect(screen.getByText("Auto L-cancel")).toBeTruthy();
    expect(screen.getByText("Input assist (3-frame buffer)")).toBeTruthy();
    expect(screen.queryByText("Score display")).toBeNull();
    expect(screen.queryByText("Damage gauge")).toBeNull();
  });

  it("lists a mod's own stages for its ruleset, its lists first (card 1298)", () => {
    render(<Editor start={newRuleset("cobalt-1.34")} />);
    const tile = (id: number) => screen.getByTestId("stages-section").querySelector(`[data-stage="${id}"]`);
    // mm's Ranked lists: Green Hill Zone and Skyworld counterpicks, Battlefield and Radical Highway starters.
    expect(tile(0x23)!.textContent).toContain("Green Hill Zone");
    expect(tile(0x23)!.getAttribute("data-role")).toBe("counterpick");
    expect(tile(0x1e)!.textContent).toContain("Skyworld");
    expect(tile(0x1e)!.getAttribute("data-role")).toBe("counterpick");
    expect(tile(0x01)!.getAttribute("data-role")).toBe("starter");
    expect(tile(0x4a)!.textContent).toContain("Radical Highway");
    expect(tile(0x4a)!.getAttribute("data-role")).toBe("starter");
    // Its other stages are Cobalt's, under Other stages: 0x07 is Dive to the Heart (P+'s Kongo Jungle), and Last
    // Corridor (P+'s Golden Temple, 0x47), on its casual list but not its Ranked one, is off.
    fireEvent.click(screen.getByTestId("other-stages-toggle"));
    expect(tile(0x47)!.textContent).toContain("Last Corridor");
    expect(tile(0x47)!.getAttribute("data-role")).toBe("off");
    expect(tile(0x07)!.textContent).toContain("Dive to the Heart");
    expect(screen.queryByText("Kongo Jungle")).toBeNull();
  });
});
