import React, { useCallback, useEffect } from "react";

import { useToasts } from "@/lib/hooks/use_toasts";
import { useWatchQueue, useWatchQueueRunner } from "@/lib/tournaments/play";
import type { CalledSet } from "@/lib/tournaments/use_tournaments";
import { calledSets, tellCalled, useOwnTournaments, useTournaments } from "@/lib/tournaments/use_tournaments";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";

import { CalledCard } from "./called_card";

const keyOf = (c: CalledSet) => `${c.tournament.code}/${c.event.event}/${c.set.id}`;

/**
 * The player's called sets, in the sidebar over the queue box on every page (docs/design/tournaments-ui.md §2):
 * the way into a set (tournaments.md decision 55). Each call (the first, a call again, the
 * end of a hold) also gets a card in the corner, with the invite's sound (lib/tournaments/notifications.ts).
 * Also keeps the player's own running tournaments read, and runs a TO's watch queue.
 */
export const CalledSets = React.memo(function CalledSets({ folded = false }: { folded?: boolean }) {
  useOwnTournaments();
  const reads = useTournaments((s) => s.reads);
  const called = calledSets(reads);
  const calls = called.map((c) => `${keyOf(c)}@${c.set.live?.calledAt}`).join(",");
  useEffect(() => {
    tellCalled(called);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [calls]);
  return (
    <>
      <WatchQueue />
      {called.map((c) => (
        <CalledCard key={keyOf(c)} called={c} folded={folded} />
      ))}
    </>
  );
});

/** A TO's queued watch (decision 56), looked for only while one is queued. */
const WatchQueue = () => {
  const waiting = useWatchQueue((s) => s.waiting != null);
  return waiting ? <WatchQueueRunner /> : null;
};

const WatchQueueRunner = () => {
  const { showError } = useToasts();
  const onError = useCallback((message: string) => showError(SpectateMessages.cantWatch(message)), [showError]);
  useWatchQueueRunner(onError);
  return null;
};
