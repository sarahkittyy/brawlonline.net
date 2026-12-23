import { GC_BUTTONS } from "@common/clip_hotkey";
import React from "react";

import { GcButtonIcon } from "@/components/gc_button_icons/gc_button_icons";
import type { PadAction, PadKind } from "@/lib/controller/controller_pads";
import { shownPad, useControllerMode } from "@/lib/controller/use_controller_mode";

import { ControllerMessages as Messages } from "./controller.messages";
import styles from "./controller.module.css";

/** Each button by the name on it; a GameCube controller's are its icons. */
const NAMES: Record<Exclude<PadKind, "gamecube">, Record<PadAction, string>> = {
  standard: {
    confirm: "A",
    back: "B",
    menu: "X",
    friends: "Y",
    settings: "☰",
    prevPage: "LB",
    nextPage: "RB",
  },
  playstation: {
    confirm: "✕",
    back: "○",
    menu: "□",
    friends: "△",
    settings: "☰",
    prevPage: "L1",
    nextPage: "R1",
  },
  switch: { confirm: "A", back: "B", menu: "X", friends: "Y", settings: "+", prevPage: "L", nextPage: "R" },
};
const GAMECUBE: Record<PadAction, string> = {
  confirm: "A",
  back: "B",
  menu: "X",
  friends: "Y",
  settings: "Start",
  prevPage: "L",
  nextPage: "R",
};

const PadButton = ({ pad, action }: { pad: PadKind; action: PadAction }) => {
  if (pad === "gamecube") {
    const button = GC_BUTTONS.find((b) => b.name === GAMECUBE[action]);
    return button ? <GcButtonIcon button={button} size={0.7} /> : null;
  }
  return <span className={styles.button}>{NAMES[pad][action]}</span>;
};

/** The button for the page before or after, at that end of the bar's pages (page_bar.tsx), while a controller is there. */
export const PageButton = ({ action }: { action: "prevPage" | "nextPage" }) => {
  const pad = useControllerMode(shownPad);
  return pad === null ? null : <PadButton pad={pad} action={action} />;
};

/** What the controller's other buttons do, in a line under the page while one can move the launcher. */
export const ControllerHints = React.memo(function ControllerHints() {
  const pad = useControllerMode(shownPad);
  if (pad === null) {
    return null;
  }
  const hint = (action: PadAction, name: string) => (
    <span className={styles.hint}>
      <PadButton pad={pad} action={action} />
      {name}
    </span>
  );
  return (
    <div className={styles.hints} data-testid="controller-hints">
      {hint("confirm", Messages.select())}
      {hint("back", Messages.back())}
      {hint("menu", Messages.menu())}
      {hint("friends", Messages.friends())}
      {hint("settings", Messages.settings())}
    </div>
  );
});
