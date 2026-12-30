import { useRef, useState } from "react";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";

/** A time as minutes and seconds, to the millisecond. */
export const precise = (seconds: number) => {
  const ms = Math.round(seconds * 1000);
  return `${Math.floor(ms / 60_000)}:${((ms % 60_000) / 1000).toFixed(3).padStart(6, "0")}`;
};

/** The seconds of a typed time ("1:02.5", "62.5", "62,5"); null when it is none. */
export const secondsOf = (text: string) => {
  const m = /^(?:(\d+):)?(\d+(?:[.,]\d*)?|[.,]\d+)$/.exec(text.trim());
  return m ? Number(m[1] ?? 0) * 60 + Number(m[2].replace(",", ".")) : null;
};

/** A time of the loop, to type over. Enter or leaving it sets it, Escape doesn't. */
export const TimeField = ({ seconds, onSet }: { seconds: number; onSet: (seconds: number) => void }) => {
  /** What is typed, until it is set. */
  const [typed, setTyped] = useState<string | null>(null);
  const dropped = useRef(false);
  const shown = precise(seconds);
  return (
    <input
      className={styles.timeField}
      aria-label={Messages.loop()}
      spellCheck={false}
      value={typed ?? shown}
      onFocus={(e) => e.target.select()}
      onChange={(e) => setTyped(e.target.value)}
      onBlur={() => {
        const to = typed === null || dropped.current ? null : secondsOf(typed);
        dropped.current = false;
        setTyped(null);
        // (A time left as it was keeps what is finer than a millisecond.)
        if (to !== null && precise(to) !== shown) {
          onSet(to);
        }
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === "Escape") {
          e.stopPropagation();
          dropped.current = e.key === "Escape";
          e.currentTarget.blur();
        }
      }}
    />
  );
};
