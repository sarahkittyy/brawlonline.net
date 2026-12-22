import type { ModBuildCodes, ModCode } from "@dolphin/mods/types";
import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, it } from "vitest";

import { CodesDialog } from "./codes_dialog";

const inputLag: ModCode = { name: "Input Lag Reduction", kind: "gecko", lines: ["04019860 91231F5C"] };
const netplay: ModCode = { name: "Netplay Community Settings", kind: "gecko", lines: ["04019860 4BFFFD9D"] };
const wind: ModCode = { name: "Disable Dreamland's Wind", kind: "gecko", lines: ["04211444 60000000"] };

const Melee = () => {
  const [codes, setCodes] = useState<ModBuildCodes>({ on: [{ ...inputLag, source: "recommended" }], yours: [] });
  return (
    <CodesDialog
      open={true}
      game="Super Smash Bros. Melee"
      codes={codes}
      lists={{
        own: [],
        ownFiles: [],
        recommended: [inputLag],
        dolphin: [netplay, wind],
        exclusive: [inputLag.name],
      }}
      database={{ kind: "idle" }}
      locked={false}
      onChange={setCodes}
      onLoadDatabase={() => undefined}
      onClose={() => undefined}
    />
  );
};

const toggle = (code: ModCode) => screen.getByRole("checkbox", { name: code.name }) as HTMLInputElement;

it("never has an exclusive code on with one that patches the same place, whichever is on first", () => {
  render(<Melee />);
  expect(toggle(netplay).disabled).toBe(true);
  expect(screen.getByLabelText("Can't be on with Input Lag Reduction")).toBeTruthy();
  expect(toggle(wind).disabled).toBe(false);
  fireEvent.click(toggle(inputLag));
  fireEvent.click(toggle(netplay));
  expect(toggle(netplay).checked).toBe(true);
  expect(toggle(inputLag).disabled).toBe(true);
  expect(screen.getByLabelText("Can't be on with Netplay Community Settings")).toBeTruthy();
});
