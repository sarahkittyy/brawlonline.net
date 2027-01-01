import type { BrawlLink } from "@common/brawl_link";
import { useQueryClient } from "@tanstack/react-query";
import log from "electron-log";
import { useCallback, useEffect } from "react";
import { useNavigate } from "react-router-dom";
import { create as createStore } from "zustand";

import { DolphinStatus, useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { usePlay } from "@/lib/dolphin/use_play";
import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useToasts } from "@/lib/hooks/use_toasts";
import { joinRoomByCode } from "@/lib/social/join_room";
import { useCreateRoom } from "@/lib/social/use_create_room";
import { useOpenTournament } from "@/lib/tournaments/open_tournament";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";
import { useSkinsView } from "@/pages/skins/skins_store";
import { useServices } from "@/services";

import { useOpenRuleset } from "./open_ruleset";
import { RulesetLinkMessages as Messages } from "./use_brawl_links.messages";
import { rememberedRulesetChanged, rulesetTitle } from "./use_remembered_ruleset";

/**
 * Acts on `brawlonline://` links (src/common/brawl_link.ts) while the main page is up: `tournament/<code>` opens
 * that tournament's page;
 * `room/create?ruleset=<code>` makes the code the account's remembered ruleset (Home's box shows
 * it from then on) and creates a room with it, as Create room does; `&private=1`: a private room. `ruleset/use?code=`
 * (the website's Enable This Ruleset) only remembers it, and shows it on the Rulesets page. `room/join?code=` joins
 * the room as Join their room does, and `watch?stream=` watches that live game (the Discord activity's buttons). `play`
 * is Play with the game booted (PlayLinks), and `mod?id=` that mod's page on the Skins page, and `wii`
 * the Wii page; none of them needs an account. Links that came in before the page was up are taken when it mounts.
 */
export const useBrawlLinks = () => {
  const { backendService } = useServices();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const openLogin = useLoginModal((s) => s.openModal);
  const { showError, showInfo, showWarning } = useToasts();
  const { create } = useCreateRoom();
  const openRuleset = useOpenRuleset();
  const openTournament = useOpenTournament();

  const handle = useCallback(
    async (link: BrawlLink) => {
      if (link.kind === "tournament") {
        // The website's tournament page: that tournament, on that event, with that set open (and watched,
        // which the page itself does once it has the tournament: tournament_view.tsx).
        const { event, set, watch } = link;
        await openTournament(link.code, {
          ...(event != null && { event }),
          ...(set != null && { set, ...(watch && { watch: 1 }) }),
        });
        return;
      }
      const uid = useAccount.getState().user?.uid;
      if (link.kind === "play") {
        navigate("/main/play");
        usePlayLink.setState({ at: Date.now() });
        return;
      }
      if (link.kind === "mod") {
        useSkinsView.setState({ openMod: link.id });
        navigate("/main/skins");
        return;
      }
      if (link.kind === "wii") {
        navigate("/main/wii");
        return;
      }
      if (!uid) {
        if (link.kind === "create-room") {
          showWarning(Messages.logInFirst());
        }
        openLogin();
        return;
      }
      if (link.kind === "join-room") {
        navigate("/main/play");
        await joinRoomByCode(link.code);
        return;
      }
      if (link.kind === "watch") {
        navigate("/main/spectate");
        try {
          const result = await window.launcher.spectate.watch(uid, link.stream);
          if (!result.ok) {
            showError(SpectateMessages.cantWatch(result.message));
          }
        } catch (err) {
          showError(SpectateMessages.cantWatch(err instanceof Error ? err.message : String(err)));
        }
        return;
      }
      const remember = async (code: string) => {
        const view = await backendService.setRememberedRuleset(code);
        rememberedRulesetChanged(queryClient, uid, view);
        if (view) {
          showInfo(Messages.usingRuleset(rulesetTitle(view)));
        }
        return view?.code;
      };
      const ruleset = link.kind === "use-ruleset" ? link.code : link.ruleset;
      const failed = (err: unknown) => {
        log.error(err);
        const status = (err as { status?: number })?.status;
        showError(status === 404 && ruleset ? Messages.unknownRuleset(ruleset) : err);
      };
      if (link.kind === "use-ruleset") {
        try {
          await remember(link.code);
          openRuleset(link.code);
        } catch (err) {
          failed(err);
        }
        return;
      }
      navigate("/main/play");
      let code: string | undefined;
      try {
        if (link.ruleset) {
          code = await remember(link.ruleset);
        } else {
          code = (await backendService.fetchRememberedRuleset())?.code;
        }
      } catch (err) {
        failed(err);
        return;
      }
      await create(code, link.isPrivate ? "private" : undefined);
    },
    [
      backendService,
      create,
      navigate,
      openLogin,
      openRuleset,
      openTournament,
      queryClient,
      showError,
      showInfo,
      showWarning,
    ],
  );

  useEffect(() => {
    const take = () => {
      window.launcher.common
        .takeBrawlLinks()
        .then(async (links) => {
          for (const link of links) {
            await handle(link);
          }
        })
        .catch(log.error);
    };
    take();
    return window.launcher.common.onBrawlLink(take);
  }, [handle]);
};

/** When a `brawlonline://play` link came in, until PlayLinks runs it; 0: none. */
const usePlayLink = createStore<{ at: number }>(() => ({ at: 0 }));

/** A play link older than this when Dolphin gets ready is dropped. */
const PLAY_LINK_WAIT_MS = 3 * 60_000;

/**
 * Runs `brawlonline://play`: Play with the game booted, offline when nobody is logged in, once Dolphin is ready (a
 * launcher the link just started may still be checking it). Its own component, so Play's hooks re-render it alone.
 */
export const PlayLinks = () => {
  const play = usePlay();
  const status = useDolphinStore((s) => s.netplayStatus);
  const at = usePlayLink((s) => s.at);
  useEffect(() => {
    if (!at) {
      return;
    }
    if (Date.now() - at > PLAY_LINK_WAIT_MS) {
      log.warn("brawlonline://play: Dolphin was not ready in time");
      usePlayLink.setState({ at: 0 });
      return;
    }
    if (status !== DolphinStatus.READY) {
      return;
    }
    usePlayLink.setState({ at: 0 });
    void play({ bootGame: true, offlineOnly: !useAccount.getState().user?.uid });
  }, [at, status, play]);
  return null;
};
