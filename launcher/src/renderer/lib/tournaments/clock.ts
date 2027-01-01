import { useEffect, useState } from "react";

/**
 * The time now, every second while `running`, for a set's clocks (`clockText`). Unlike `useNow` it goes on beside an
 * open game (lib/launcher_quiet.ts): the player who is away from the launcher is the one the clock is about, and a
 * launcher on a second screen showed one that stood still.
 */
export function useClock(running: boolean): number {
  const [, tick] = useState(0);
  useEffect(() => {
    if (!running) {
      return;
    }
    const again = () => tick((n) => n + 1);
    const timer = setInterval(again, 1000);
    // (A hidden window's timers are slowed down: right again the moment it shows.)
    document.addEventListener("visibilitychange", again);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", again);
    };
  }, [running]);
  return Date.now();
}
