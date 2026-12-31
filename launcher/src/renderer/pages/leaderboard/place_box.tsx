import React, { useCallback, useEffect, useRef, useState } from "react";

import { LeaderboardPageMessages as Messages } from "./leaderboard_page.messages";
import styles from "./leaderboard_page.module.css";

/** The pause in typing after which the box goes to the place typed. */
export const PLACE_PAUSE_MS = 500;

/**
 * The "#" head as a button that opens into a text box: a place typed in it is gone to after a pause, or at once with Enter. It is the "#" button again when
 * it is left.
 */
export const PlaceBox = React.memo(function PlaceBox({ onPlace }: { onPlace: (place: number) => void }) {
  const [text, setText] = useState("");
  const timer = useRef<ReturnType<typeof setTimeout>>();
  useEffect(() => () => clearTimeout(timer.current), []);

  const go = useCallback(
    (typed: string) => {
      clearTimeout(timer.current);
      if (typed !== "") {
        onPlace(Number(typed));
      }
    },
    [onPlace],
  );

  return (
    <input
      type="text"
      inputMode="numeric"
      autoComplete="off"
      maxLength={5}
      className={styles.placeBox}
      placeholder={Messages.position()}
      title={Messages.goToPlace()}
      aria-label={Messages.goToPlace()}
      data-testid="leaderboard-place"
      value={text}
      onChange={(e) => {
        const typed = e.target.value.replace(/\D/g, "");
        setText(typed);
        clearTimeout(timer.current);
        timer.current = setTimeout(() => go(typed), PLACE_PAUSE_MS);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          go(text);
        } else if (e.key === "Escape" && text !== "") {
          e.stopPropagation();
          clearTimeout(timer.current);
          setText("");
        }
      }}
      onBlur={() => {
        clearTimeout(timer.current);
        setText("");
      }}
    />
  );
});
