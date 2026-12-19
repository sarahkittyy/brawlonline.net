import { onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import { PRODUCT_NAME } from "@common/product";
import { IsoValidity } from "@common/types";
import { useCallback, useRef } from "react";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { HeaderMessages as Messages } from "@/app/header/header.messages";
import { emissaryNeedsSetUp, useEmissary } from "@/lib/emissary/use_emissary";
import type { EmissaryResume } from "@/lib/emissary/use_emissary_dialog";
import { useEmissaryDialog } from "@/lib/emissary/use_emissary_dialog";
import { installGame } from "@/lib/games/use_games";
import { settledAccount, useAccount } from "@/lib/hooks/use_account";
import { useAppStore } from "@/lib/hooks/use_app_store";
import { useIsoVerification } from "@/lib/hooks/use_iso_verification";
import { useOnlineGameStore } from "@/lib/hooks/use_online_game";
import { useSettings } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useServices } from "@/services";

import { startStep, watchStart } from "./start_watch";
import { useDolphinActions } from "./use_dolphin_actions";

/** The two dialogs Play can open (the header renders them), so Play works from anywhere. */
export const usePlayDialogs = create(
  combine({ startGameOpen: false, activateOnlineOpen: false }, (set) => ({
    setStartGameOpen: (open: boolean) => set({ startGameOpen: open }),
    setActivateOnlineOpen: (open: boolean) => set({ activateOnlineOpen: open }),
  })),
);

type PlayOptions = { offlineOnly?: boolean; bootGame?: boolean; resume?: EmissaryResume };

/**
 * The Play button's checks and launch (Slippi's `onPlay`): logged in and online, a play key on
 * disk, a valid disc image, then the netplay Dolphin. Resolves to whether the game was started;
 * when a check fails it shows its dialog or error, as the Play button does. `offlineOnly` skips the
 * account checks (Play offline); `bootGame` boots P+ even when the Play button is set to open
 * Dolphin only (a hand-off: an invite, a room, Create room). `resume` is what EmissaryRecomp's popup runs when it
 * opens here and its Play is pressed (a hand-off's own retry); by default, this Play again.
 */
export const usePlay = () => {
  const { dolphinService, backendService, modsService } = useServices();
  const currentUser = useAccount((store) => store.user);
  const isoPath = useSettings((store) => store.settings.isoPath) || undefined;
  const playWith = useSettings((store) => store.settings.playProjectPlusWith);
  const isOnline = useAppStore((state) => state.isOnline);
  const { showError } = useToasts();
  const { launchNetplay } = useDolphinActions(dolphinService);
  const { setStartGameOpen, setActivateOnlineOpen } = usePlayDialogs();

  // This Play as it is at the latest render: what EmissaryRecomp's popup runs by default, once it is set up.
  const playRef = useRef<(options?: PlayOptions) => Promise<boolean>>(async () => false);

  const play = useCallback(
    async ({ offlineOnly, bootGame, resume }: PlayOptions = {}): Promise<boolean> =>
      watchStart("Play", async () => {
        if (!offlineOnly) {
          // Ensure user is logged in
          if (!currentUser || !isOnline) {
            setStartGameOpen(true);
            return false;
          }

          // Ensure user has a valid play key. Asked once the account's user data has come back: a link that
          // started the launcher gets here before it has (settledAccount).
          startStep("the account's data (settledAccount)");
          const { userData, serverError } = await settledAccount();
          if (!userData?.playKey && !serverError) {
            setActivateOnlineOpen(true);
            return false;
          }

          if (userData?.playKey) {
            // Ensure the play key is saved to disk
            try {
              startStep("the play key on disk (assertPlayKey)");
              await backendService.assertPlayKey(userData.playKey);
            } catch (err) {
              showError(err);
              return false;
            }
          }
        }

        // Every game plays on the Brawl disc set in Settings, the mods too: Other Games lists none of its catalog games
        // without it (do_refresh_catalog_games), so a mod's Play without it said to add the game in Other Games.
        if (!isoPath) {
          showError(Messages.noMeleeIsoFile());
          return false;
        }

        // Only the two NTSC-U Brawl images are accepted (every player must run the same data).
        if (useIsoVerification.getState().validity === IsoValidity.INVALID) {
          showError(Messages.isoWillNotWork(PRODUCT_NAME));
          return false;
        }

        // A mod the client is switched to (the logo's menu): the player's game of it in Other Games, with its own
        // disc and card (and EmissaryRecomp when Project+ plays there and a release plays mods). Read now, not at the
        // last render: joining another game's room switches the game and plays at once (public_rooms.tsx), before
        // React has rendered this hook again, and a stale id booted Project+ for a Cobalt X room.
        const game = onlineGame(useOnlineGameStore.getState().id);
        if (game.id !== PPLUS_ONLINE_GAME) {
          try {
            startStep(`${game.name}'s start (playOnlineGame)`);
            let started = await modsService.playOnlineGame(game.id);
            // None of the player's games is one: Other Games' download of it (the one switching started, else a new
            // one; the sidebar shows it), then the game.
            if (started.status === "notSetUp" && game.catalogId) {
              if (!(await installGame(game.catalogId))) {
                return false; // installGame said why
              }
              started = await modsService.playOnlineGame(game.id);
            }
            if (started.status === "started") {
              return true;
            }
            showError(
              started.status === "notSetUp" ? Messages.modNotSetUp(game.name) : Messages.modNotSupported(game.name),
            );
          } catch (err) {
            showError(err);
          }
          return false;
        }

        // Play with EmissaryRecomp before it is set up: its popup, with Download (Project Punch's, on Home), not Dolphin.
        if (playWith === "emissary" && emissaryNeedsSetUp(useEmissary.getState().state)) {
          useEmissaryDialog.getState().openDialog(resume ?? (() => playRef.current({ offlineOnly, bootGame })));
          return false;
        }

        return await launchNetplay(bootGame);
      }),
    [
      playWith,
      modsService,
      currentUser,
      isOnline,
      launchNetplay,
      isoPath,
      showError,
      backendService,
      setStartGameOpen,
      setActivateOnlineOpen,
    ],
  );
  playRef.current = play;
  return play;
};
