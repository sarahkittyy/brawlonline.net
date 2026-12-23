import type { ListingItem } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useState } from "react";

import { animationsOff } from "@/lib/motion/animations_off";

import styles from "./skins_page.module.css";

/** How long a screenshot shows while the mouse rests on a card, and how many of them go by. */
const STEP_MS = 1300;
const MOST = 6;

const still = () => animationsOff() || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

/** A mod's picture; its other screenshots go by while the mouse (or the focus) is on it. */
export const CoverShots = ({ item, placeholder }: { item: ListingItem; placeholder: React.ReactNode }) => {
  const [on, setOn] = useState(false);
  const [at, setAt] = useState(0);
  const shots = item.shots.slice(0, MOST);
  const count = shots.length;
  const next = count > 1 ? (at + 1) % count : 0;
  const nextUrl = next === 0 ? item.thumb : shots[next]?.full;

  // The next one is fetched only once it is wanted, and shows once it is there.
  useEffect(() => {
    if (!on || count < 2 || !nextUrl || still()) {
      return;
    }
    let live = true;
    const image = new Image();
    const timer = setTimeout(() => {
      image.onload = () => live && setAt(next);
      image.src = nextUrl;
    }, STEP_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [on, count, next, nextUrl]);

  const enter = () => setOn(true);
  const leave = () => {
    setOn(false);
    setAt(0);
  };
  const url = at === 0 ? item.thumb : shots[at]?.full;
  return (
    <span className={styles.cover} onMouseEnter={enter} onMouseLeave={leave}>
      {url ? <img key={url} src={url} alt="" loading="lazy" draggable={false} /> : placeholder}
      {on && count > 1 && (
        <span className={styles.dots}>
          {shots.map((s, i) => (
            <span key={s.full} className={clsx(styles.dot, i === at && styles.dotOn)} />
          ))}
        </span>
      )}
    </span>
  );
};
