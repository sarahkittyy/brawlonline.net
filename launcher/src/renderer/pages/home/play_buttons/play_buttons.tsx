import type { QueueTarget } from "@dolphin/hand_off_target";
import React, { useState } from "react";

import { useBrawlbackState } from "@/lib/brawlback/use_brawlback";
import { useHandOff } from "@/lib/social/use_hand_off";
import { useRoomList } from "@/lib/social/use_room_list";

import { PlayButtonsView } from "./play_buttons_view";

/**
 * Play unranked / Play ranked / Play 2v2: the game goes to that mode's character select, started first when
 * it isn't running (a `queue` hand-off, docs/rooms-protocol.md §5). 2v2's counts come from the room list's poll
 * (`GET /v1/rooms` `queues` and `playing`).
 */
export const PlayButtons = React.memo(function PlayButtons() {
  const { uid, query } = useRoomList();
  const handOff = useHandOff();
  const [starting, setStarting] = useState<QueueTarget>();
  const brawlback = useBrawlbackState();

  const play = async (queue: QueueTarget) => {
    setStarting(queue);
    try {
      await handOff(queue);
    } finally {
      setStarting(undefined);
    }
  };

  const known = uid && !query.isError;
  const queues = known ? query.data?.queues : undefined;
  const playing = known ? query.data?.playing : undefined;
  return (
    <PlayButtonsView
      // A server before 2v2 sends no twos: 0 in queue, the in-game count not shown.
      twosQueue={queues ? queues.twos ?? 0 : undefined}
      twosPlaying={playing?.twos}
      etas={known ? query.data?.queueEta : undefined}
      starting={starting}
      brawlback={brawlback?.status === "ready"}
      onPlay={(q) => void play(q)}
    />
  );
});
