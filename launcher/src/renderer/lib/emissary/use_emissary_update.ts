import { useCallback } from "react";
import { useNavigate } from "react-router-dom";

import type { LauncherUpdateAction } from "@/app/header/play_button/launcher_update";
import { usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { ADDONS_SETTINGS_PATH } from "@/pages/settings/addons_settings/paths";

import { installEmissary, useEmissary } from "./use_emissary";

/**
 * EmissaryRecomp's update in the sidebar, as the launcher's own (Sarah's board, 2026-12-01: "there's no feedback when
 * emissary is updating, there should be the update feedback on the left, like there is for a normal brawl online
 * update-- it should say emissary though"): "Update" and "Emissary v0.7.6 → v0.7.8" while Play plays with it and a
 * newer release is out, filled while it downloads (Play's update before a start, the auto-update, Update Now or this
 * button). A click downloads it (staged while the game is open); one already downloaded and waiting for the game to
 * close opens Settings > Add-ons, which says so. Null while there is nothing to update.
 */
export const useEmissaryUpdate = (): LauncherUpdateAction | null => {
  const [playWith] = usePlayProjectPlusWith();
  const state = useEmissary((s) => s.state);
  const navigate = useNavigate();
  const { showError } = useToasts();
  const staged = state?.staged ?? null;

  const onClick = useCallback(() => {
    if (staged) {
      navigate(ADDONS_SETTINGS_PATH);
      return;
    }
    void installEmissary().then(() => {
      const error = useEmissary.getState().state?.error;
      if (error) {
        showError(error);
      }
    });
  }, [staged, navigate, showError]);

  const installed = state?.installed?.version;
  if (playWith !== "emissary" || !state || !installed) {
    return null;
  }
  const job = state.job;
  const downloading = job != null && job.kind === "update" && job.phase !== "gameFiles";
  const next = staged ?? (!state.upToDate && state.latest ? state.latest.version : null);
  if (!downloading && (!next || next === installed)) {
    return null;
  }
  // Unpacking comes after the whole download: it stays full.
  const fill = !downloading ? undefined : job.phase === "unpack" ? 1 : job.total > 0 ? job.current / job.total : 0;
  return {
    currentVersion: installed,
    newVersion: next ?? installed,
    downloadProgress: fill,
    disabled: false,
    onClick,
    title: undefined,
    product: AddonsSettingsMessages.emissaryShort(),
  };
};
