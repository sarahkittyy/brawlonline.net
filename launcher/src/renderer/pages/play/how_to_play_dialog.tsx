import { INPUT_DELAY_NORMAL, inputDelayFromFrames, MATCH_OFFLINE_FRAMES } from "@common/input_delay";
import React from "react";

import { useHowToPlayAsked, useInputDelay, useOfflineInputDelay } from "@/lib/hooks/use_settings";

import { HowToPlayDialogView } from "./how_to_play_dialog_view";

/**
 * "How do you want to play?" (docs/design/every-game.md §4; Sarah's design and words, her board 2026-12-05/06): once,
 * on the first start and once for everyone after the update that brought it. Lowest is the default (Automatic,
 * Normal); Match offline sets the delay Settings > Game's Match Offline sets. A player who already fixed their delay
 * keeps it unless they pick Match offline. "Same delay offline" (checked, as the setting is by default) is Settings >
 * Game's Offline: Match Online switch.
 */
export const HowToPlayDialog = React.memo(function HowToPlayDialog() {
  const [asked, setAsked] = useHowToPlayAsked();
  const [inputDelay, setInputDelay] = useInputDelay();
  const [offlineToo, setOfflineToo] = useOfflineInputDelay();
  const offline = inputDelayFromFrames(MATCH_OFFLINE_FRAMES);
  return (
    <HowToPlayDialogView
      open={!asked}
      initial={inputDelay === offline ? "offline" : "lowest"}
      initialOffline={offlineToo ?? true}
      onDone={(way, sameOffline) => {
        void (async () => {
          if (sameOffline !== (offlineToo ?? true)) {
            await setOfflineToo(sameOffline);
          }
          if (way === "offline") {
            await setInputDelay(offline);
          } else if (inputDelay === offline) {
            await setInputDelay(INPUT_DELAY_NORMAL);
          }
          await setAsked(true);
        })();
      }}
    />
  );
});
