import type { QueueTarget } from "@dolphin/hand_off_target";
import React, { useState } from "react";

import { brawlbackSetUpDone, brawlbackUpdating, useBrawlbackState } from "@/lib/brawlback/use_brawlback";
import { useBrawlbackCrossplay, usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useHandOff } from "@/lib/social/use_hand_off";
import { useRoomList } from "@/lib/social/use_room_list";

import { PlayButtonsView } from "./play_buttons_view";

/**
 * Play unranked / Play ranked / Play 2v2: the game goes to that mode's character select, started first when
 * it isn't running (a `queue` hand-off, docs/rooms-protocol.md §5). 2v2's counts come from the room list's poll
 * (`GET /v1/rooms` `queues` and `playing`).
 *
 * Brawlback crossplay: once its set-up is done, Brawlback's button beside Unranked's (the `brawlbackCrossplay` setting,
 * the same as the switch on Settings > Add-ons' card), also while a newer Brawlback release is being installed. In any
 * other state (no account, the set-up, "outdated") Home shows nothing of Brawlback: connecting an account is
 * Settings > Add-ons' and Other Games'.
 */
export const PlayButtons = React.memo(function PlayButtons() {
  const { uid, query } = useRoomList();
  const handOff = useHandOff();
  const [starting, setStarting] = useState<QueueTarget>();
  const brawlback = useBrawlbackState();
  const [crossplay, setCrossplay] = useBrawlbackCrossplay();
  const [playWith] = usePlayProjectPlusWith();
  const { showError } = useToasts();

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
      brawlback={
        brawlbackSetUpDone(brawlback)
          ? {
              on: crossplay,
              emissary: playWith === "emissary",
              updating: brawlbackUpdating(brawlback),
              onChange: (on) => void setCrossplay(on).catch(showError),
            }
          : undefined
      }
      onPlay={(q) => void play(q)}
    />
  );
});
