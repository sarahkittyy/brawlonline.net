import type { QueueTarget } from "@dolphin/hand_off_target";
import React, { useState } from "react";
import { useNavigate } from "react-router-dom";

import { brawlbackSetUpDone, brawlbackUpdating, useBrawlbackState } from "@/lib/brawlback/use_brawlback";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useBrawlbackCrossplay, useHideBrawlbackOnHome } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useHandOff } from "@/lib/social/use_hand_off";
import { useRoomList } from "@/lib/social/use_room_list";
import { ADDONS_SETTINGS_PATH, BRAWLBACK_FLASH_STATE } from "@/pages/settings/addons_settings/paths";

import { PlayButtonsView } from "./play_buttons_view";

/**
 * Play unranked / Play ranked / Play 2v2: the game goes to that mode's character select, started first when
 * it isn't running (a `queue` hand-off, docs/rooms-protocol.md §5). 2v2's counts come from the room list's poll
 * (`GET /v1/rooms` `queues` and `playing`).
 *
 * Brawlback crossplay: Brawlback's button beside Unranked's. Once its set-up is done (also while a newer Brawlback
 * release is being installed) it is the `brawlbackCrossplay` setting, the same as the switch on Settings > Add-ons'
 * card. In any other state (no account, the set-up, "outdated") it is crossed out and opens that card, which flashes
 * (Sarah's board, 2026-12-02: "if you don't have it linked, it opens settings > addons and gives a little glow flash
 * to the brawlback add-on."). Nothing where Brawlback can't be used (macOS), before main has said which, or with
 * Settings > Add-ons' "Hide Brawlback on homepage" on (`hideBrawlbackOnHome`).
 * Nor while the client is switched to a mod (that crossplay is Project+'s only). A game without the 2v2 queue (Cobalt,
 * REX) has no Play 2v2.
 */
export const PlayButtons = React.memo(function PlayButtons() {
  const { uid, query } = useRoomList();
  const handOff = useHandOff();
  const [starting, setStarting] = useState<QueueTarget>();
  const brawlback = useBrawlbackState();
  const [crossplay, setCrossplay] = useBrawlbackCrossplay();
  const [hidden] = useHideBrawlbackOnHome();
  const { showError } = useToasts();
  const navigate = useNavigate();
  const { game, ranked } = useOnlineGame();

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
      twos={game.twos}
      // A server before 2v2 sends no twos: 0 in queue, the in-game count not shown.
      twosQueue={queues ? queues.twos ?? 0 : undefined}
      twosPlaying={playing?.twos}
      etas={known ? query.data?.queueEta : undefined}
      starting={starting}
      brawlback={
        // That crossplay is Project+'s only: no button while switched to a mod.
        hidden || ranked != null
          ? undefined
          : brawlbackSetUpDone(brawlback)
          ? {
              on: crossplay,
              updating: brawlbackUpdating(brawlback),
              onChange: (on) => void setCrossplay(on).catch(showError),
            }
          : brawlback && brawlback.status !== "unsupported"
          ? { onSetUp: () => navigate(ADDONS_SETTINGS_PATH, { state: BRAWLBACK_FLASH_STATE }) }
          : undefined
      }
      onPlay={(q) => void play(q)}
    />
  );
});
