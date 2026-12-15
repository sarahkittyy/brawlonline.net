import type { SpectateState } from "@spectate/types";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { useAccount } from "@/lib/hooks/use_account";
import { useLauncherQuiet } from "@/lib/launcher_quiet";
import { useSharedPoll } from "@/lib/shared_poll";
import { useLiveFeed, useLiveFeedOn } from "@/lib/social/feeds";

/** How often the live games are fetched while the Spectate tab is open (the server answers from a 1 s snapshot). */
export const LIVE_POLL_MS = 3000;

/**
 * `GET /v1/live`, polled while the Spectate tab is shown (docs/design/spectating.md §6.1), not while quiet. With
 * `feed` (Spectate's list) it asks for the social stream's live games feed instead and stops polling once it comes
 * (feeds.ts); `enabled: false` reads nothing (the sidebar's count, when the room list feed has it). Spectate, the
 * Friends tab and the sidebar's count share the one query and its one poll (shared_poll.ts).
 */
export const useLiveGames = (pollMs: number = LIVE_POLL_MS, { feed = true, enabled = true } = {}) => {
  const uid = useAccount((s) => s.user?.uid);
  const quiet = useLauncherQuiet((s) => s.quiet);
  useLiveFeed(feed && enabled);
  const feedOn = useLiveFeedOn();
  const refetchInterval = useSharedPoll(
    `liveGames:${uid}`,
    quiet || feedOn || !enabled || uid == null ? false : pollMs,
  );
  const query = useQuery({
    queryKey: ["liveGames", uid],
    queryFn: () => window.electron.spectate.list(uid!),
    enabled: enabled && uid != null,
    refetchInterval,
    staleTime: feedOn ? Infinity : 0,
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
