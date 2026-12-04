// Settings > Add-ons (was Training): Project Punch and EmissaryRecomp, each a card with the same
// download / update / remove (docs/design/brawl-recompiled.md §4.1), and Brawlback's below them: the player's
// Brawlback account and its set-up (docs/design/brawlback-crossplay.md).
import { formatBytes } from "@common/disk_space";
import { BRAWLBACK_NAME, BRAWLBACK_SITE_URL } from "@dolphin/brawlback/types";
import { EMISSARY_REPO_URL } from "@dolphin/emissary/types";
import React, { useEffect, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";
import {
  cancelBrawlbackConnect,
  cancelBrawlbackJob,
  connectBrawlback,
  disconnectBrawlback,
  removeBrawlback,
  setUpBrawlback,
  useBrawlbackState,
} from "@/lib/brawlback/use_brawlback";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import {
  cancelEmissary,
  emissaryAction,
  installEmissary,
  refreshEmissary,
  removeEmissary,
  useEmissary,
  watchEmissary,
} from "@/lib/emissary/use_emissary";
import { useEmissaryHint } from "@/lib/emissary/use_emissary_hint";
import {
  useBrawlbackBuffer,
  useBrawlbackCrossplay,
  useBrawlbackDelay,
  useBrawlbackMaxPing,
  useEmissaryAutoUpdate,
  useHideBrawlbackOnHome,
  usePlayProjectPlusWith,
} from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";

import { GameSettingsMessages } from "../game_settings/game_settings.messages";
import { emissaryUsable } from "../game_settings/play_project_plus_with_view";
import { TrainingSettings } from "../training_settings/training_settings";
import { AddonsSettingsMessages as Messages } from "./addons_settings.messages";
import { BrawlbackSettingView } from "./brawlback_setting_view";
import { EmissarySettingView } from "./emissary_setting_view";
import { flashesBrawlback, GAME_SETTINGS_PATH } from "./paths";

/** How long Brawlback's card flashes when Home's Brawlback button brought the player here (its animation's length). */
const BRAWLBACK_FLASH_MS = 2000;

export const AddonsSettings = React.memo(function AddonsSettings() {
  const state = useEmissary((s) => s.state);
  const [autoUpdate, setAutoUpdate] = useEmissaryAutoUpdate();
  const [playWith, setPlayWith] = usePlayProjectPlusWith();
  const gameOpen = useDolphinStore((store) => store.netplayOpened);
  const location = useLocation();
  // The card glows on the first visit since EmissaryRecomp came (use_emissary_hint.ts), and the way here stops glowing;
  // not when Home's Brawlback button brought the player here: Brawlback's card is the one that flashes then.
  const [glow] = useState(() => !useEmissaryHint.getState().seen && !flashesBrawlback(location.state));
  const { showError } = useToasts();
  const navigate = useNavigate();
  const [busy, setBusy] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const brawlback = useBrawlbackState();
  const [crossplay, setCrossplay] = useBrawlbackCrossplay();
  const [hideOnHome, setHideOnHome] = useHideBrawlbackOnHome();
  const [brawlbackDelay, setBrawlbackDelay] = useBrawlbackDelay();
  const [brawlbackBuffer, setBrawlbackBuffer] = useBrawlbackBuffer();
  const [brawlbackMaxPing, setBrawlbackMaxPing] = useBrawlbackMaxPing();
  const [brawlbackBusy, setBrawlbackBusy] = useState(false);
  const [confirmRemoveBrawlback, setConfirmRemoveBrawlback] = useState(false);
  const [brawlbackFlash, setBrawlbackFlash] = useState(false);

  // Home's Brawlback button, before Brawlback is set up, comes here with BRAWLBACK_FLASH_STATE: its card flashes.
  useEffect(() => {
    if (!flashesBrawlback(location.state)) {
      return;
    }
    setBrawlbackFlash(true);
    const timer = window.setTimeout(() => setBrawlbackFlash(false), BRAWLBACK_FLASH_MS);
    return () => window.clearTimeout(timer);
  }, [location.key, location.state]);

  useEffect(() => {
    watchEmissary();
    void refreshEmissary(true);
    useEmissaryHint.getState().markSeen();
  }, []);

  // Its first download here is the player turning it on: once it can play, Play Project+ with says EmissaryRecomp
  // (a player: "I went here to enable it, but which one do i select to enable it?"). An update or the game files
  // again leave the choice alone, and so does an open game (the choice is locked then). The install goes on in main
  // with the page closed, and this still runs then.
  const get = async () => {
    const first = emissaryAction(state) === "download";
    await installEmissary();
    if (first && emissaryUsable(useEmissary.getState().state) && !useDolphinStore.getState().netplayOpened) {
      await setPlayWith("emissary").catch(showError);
    }
  };

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
    }
  };

  const runBrawlback = async (fn: () => Promise<unknown>) => {
    setBrawlbackBusy(true);
    try {
      await fn();
    } catch (err) {
      showError(err);
    } finally {
      setBrawlbackBusy(false);
    }
  };

  return (
    <div>
      <TrainingSettings />
      <EmissarySettingView
        state={state}
        autoUpdate={autoUpdate}
        busy={busy}
        onGet={() => void get()}
        onCancel={cancelEmissary}
        onRemove={() => setConfirmRemove(true)}
        onOpenFolder={() => state && void window.electron.shell.openPath(state.folder)}
        onOpenRepo={() => void window.electron.shell.openExternal(EMISSARY_REPO_URL)}
        onChooseDisc={() => navigate(GAME_SETTINGS_PATH)}
        onAutoUpdate={(value) => void setAutoUpdate(value)}
        playWithEmissary={playWith === "emissary"}
        playWithDisabledReason={gameOpen ? GameSettingsMessages.closeDolphinToChange() : undefined}
        onPlayWithEmissary={(on) => void setPlayWith(on ? "emissary" : "dolphin")}
        glow={glow && state?.supported !== false}
      />
      <ConfirmationModal
        open={confirmRemove}
        onClose={() => setConfirmRemove(false)}
        onSubmit={() => void run(removeEmissary)}
        title={Messages.remove()}
      >
        {Messages.removeConfirm()}
      </ConfirmationModal>
      <BrawlbackSettingView
        state={brawlback}
        crossplay={crossplay}
        emissary={playWith === "emissary"}
        busy={brawlbackBusy}
        onConnect={() => void runBrawlback(connectBrawlback)}
        onCancelConnect={cancelBrawlbackConnect}
        onDisconnect={() => void runBrawlback(disconnectBrawlback)}
        onRetry={() => void runBrawlback(setUpBrawlback)}
        onCancelJob={cancelBrawlbackJob}
        onRemove={() => setConfirmRemoveBrawlback(true)}
        onOpenFolder={() => brawlback && void window.electron.shell.openPath(brawlback.folder)}
        onOpenSite={() => void window.electron.shell.openExternal(BRAWLBACK_SITE_URL)}
        onChooseDisc={() => navigate(GAME_SETTINGS_PATH)}
        onCrossplay={(value) => void setCrossplay(value).catch(showError)}
        hideOnHome={hideOnHome}
        onHideOnHome={(value) => void setHideOnHome(value).catch(showError)}
        latency={{ delay: brawlbackDelay, buffer: brawlbackBuffer, maxPing: brawlbackMaxPing }}
        onLatency={(value) => {
          // One setting changes at a time; only that one is written.
          if (value.delay !== brawlbackDelay) {
            void setBrawlbackDelay(value.delay).catch(showError);
          }
          if (value.buffer !== brawlbackBuffer) {
            void setBrawlbackBuffer(value.buffer).catch(showError);
          }
          if (value.maxPing !== brawlbackMaxPing) {
            void setBrawlbackMaxPing(value.maxPing).catch(showError);
          }
        }}
        flash={brawlbackFlash}
      />
      {/* Remove asks first, as EmissaryRecomp's: what goes is named by its folder and its size (no new words). */}
      <ConfirmationModal
        open={confirmRemoveBrawlback}
        onClose={() => setConfirmRemoveBrawlback(false)}
        onSubmit={() => void runBrawlback(removeBrawlback)}
        title={`${Messages.remove()} ${BRAWLBACK_NAME}`}
      >
        <div style={{ overflowWrap: "anywhere" }}>{brawlback?.folder}</div>
        {brawlback?.dolphin.installed && (
          <div style={{ opacity: 0.7 }}>{formatBytes(brawlback.dolphin.installed.bytes)}</div>
        )}
      </ConfirmationModal>
    </div>
  );
});
