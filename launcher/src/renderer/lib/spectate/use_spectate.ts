import type { SpectateState } from "@spectate/types";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { useAccount } from "@/lib/hooks/use_account";
import { useLauncherQuiet } from "@/lib/launcher_quiet";

/** How often the live games are fetched while the Spectate tab is open (the server answers from a 1 s snapshot). */
export const LIVE_POLL_MS = 3000;

/** `GET /v1/live`, polled while the Spectate tab is shown (docs/design/spectating.md §6.1), not while quiet. */
export const useLiveGames = (pollMs: number = LIVE_POLL_MS) => {
  const uid = useAccount((s) => s.user?.uid);
  const quiet = useLauncherQuiet((s) => s.quiet);
  const query = useQuery({
    queryKey: ["liveGames", uid],
    queryFn: () => window.electron.spectate.list(uid!),
    enabled: uid != null,
    refetchInterval: quiet ? false : pollMs,
    retry: false,
  });
  return { uid, query };
};

const IDLE: SpectateState = {
  status: "idle",
  stream: null,
  entry: null,
  spectators: 0,
  autoPlay: false,
  waitingForGame: false,
};

/** What the launcher is watching (the main process's SpectateClient). */
export const useSpectateState = (): SpectateState => {
  const [state, setState] = useState<SpectateState>(IDLE);
  useEffect(() => {
    let alive = true;
    void window.electron.spectate.getState().then((s) => alive && setState(s));
    const off = window.electron.spectate.onStateChange((s) => setState(s));
    return () => {
      alive = false;
      off();
    };
  }, []);
  return state;
};

/** The time now, every `ms` (a row's game time ticks between polls); stopped while the launcher is quiet. */
export const useNow = (ms = 1000): number => {
  const [now, setNow] = useState(() => Date.now());
  const quiet = useLauncherQuiet((s) => s.quiet);
  useEffect(() => {
    if (quiet) {
      return;
    }
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [ms, quiet]);
  return now;
};
