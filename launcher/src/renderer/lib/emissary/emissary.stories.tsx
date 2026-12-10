import type { EmissaryFallback, EmissaryState } from "@dolphin/emissary/types";
import Alert from "@mui/material/Alert";

import { LauncherUpdateButton, UpdatingButton } from "@/app/header/play_button/play_button";
import { LauncherUpdateRing, SetupRing } from "@/app/shell/update_ring";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { EmissarySettingView } from "@/pages/settings/addons_settings/emissary_setting_view";
import { PlayProjectPlusWithView } from "@/pages/settings/game_settings/play_project_plus_with_view";

import { EmissaryDialogView } from "./emissary_dialog_view";
import { emissaryFallbackText } from "./emissary_fallback";

export default {
  title: "lib/EmissaryRecomp",
};

const noop = () => undefined;
const latest = {
  version: "v0.6.0",
  assetName: "BrawlRecompiled-v0.6.0-Windows.zip",
  url: "https://github.com/kalomaze/EmissaryRecomp/releases/download/v0.6.0/BrawlRecompiled-v0.6.0-Windows.zip",
  size: 208_641_617,
  sha256: null,
  manifestUrl: null,
  manifest: null,
};
const base: EmissaryState = {
  status: "notInstalled",
  folder: "C:\\Users\\you\\AppData\\Roaming\\Brawl Online\\netplay\\emissary-recomp",
  supported: true,
  installed: null,
  gameFiles: null,
  gameFilesCurrent: false,
  discReady: true,
  latest,
  latestError: null,
  upToDate: false,
  downloadBytes: latest.size,
  diskBytes: 7_759_011_557,
  staged: null,
  job: null,
  running: false,
  error: null,
  interpolates: false,
};
const installed = (version: string) => ({
  version,
  programBytes: 452_000_000,
  installedAt: "2026-11-12T20:00:00.000Z",
  playsOnline: true,
  brawlOnline: null,
  switchesGames: false,
});
const files = { bytes: 7_296_000_000 };

const states: Record<string, EmissaryState> = {
  unavailable: { ...base, status: "unavailable", supported: false, latest: null, downloadBytes: 0 },
  // Linux without AVX2 (bug report #489), installed before this launcher said so: Remove stays.
  needsNewerCpu: {
    ...base,
    status: "needsNewerCpu",
    supported: false,
    latest: null,
    downloadBytes: 0,
    installed: installed("v0.7.12"),
  },
  needsDisc: { ...base, status: "needsDisc", discReady: false },
  notInstalled: base,
  downloading: {
    ...base,
    status: "downloading",
    job: { kind: "install", phase: "download", current: 86_000_000, total: latest.size },
  },
  unpacking: { ...base, status: "downloading", job: { kind: "install", phase: "unpack", current: 0, total: 0 } },
  preparingFiles: {
    ...base,
    status: "preparingFiles",
    installed: installed("v0.6.0"),
    job: { kind: "gameFiles", phase: "gameFiles", current: 37, total: 100 },
  },
  needsFiles: {
    ...base,
    status: "needsFiles",
    installed: installed("v0.6.0"),
    upToDate: true,
    downloadBytes: 0,
    diskBytes: 7_300_000_000,
  },
  ready: {
    ...base,
    status: "ready",
    installed: installed("v0.6.0"),
    gameFiles: files,
    gameFilesCurrent: true,
    upToDate: true,
    downloadBytes: 0,
    diskBytes: 0,
  },
  updateAvailable: {
    ...base,
    status: "updateAvailable",
    installed: installed("v0.5.3"),
    gameFiles: files,
    gameFilesCurrent: true,
    diskBytes: 0,
  },
  staged: {
    ...base,
    status: "running",
    running: true,
    installed: installed("v0.6.0"),
    gameFiles: files,
    gameFilesCurrent: true,
    staged: "v0.6.1",
    upToDate: true,
    downloadBytes: 0,
    diskBytes: 0,
  },
  offlineOnly: {
    ...base,
    status: "ready",
    installed: { ...installed("v0.6.0"), playsOnline: false },
    gameFiles: files,
    gameFilesCurrent: true,
    upToDate: true,
    downloadBytes: 0,
    diskBytes: 0,
  },
  error: {
    ...base,
    error: "Not enough space on drive C: for EmissaryRecomp: 7.6 GB needed, 2.1 GB free.",
  },
};

const card =
  (state: EmissaryState, { playWith = false, glow = false, gameOpen = false } = {}) =>
  () =>
    (
      <div style={{ width: 640, padding: 16 }}>
        <EmissarySettingView
          state={state}
          autoUpdate={true}
          onGet={noop}
          onCancel={noop}
          onRemove={noop}
          onOpenFolder={noop}
          onOpenRepo={noop}
          onChooseDisc={noop}
          onAutoUpdate={noop}
          playWithEmissary={playWith}
          playWithDisabledReason={gameOpen ? "Close Dolphin to change this setting" : undefined}
          onPlayWithEmissary={noop}
          glow={glow}
        />
      </div>
    );

export const CardUnavailable = card(states.unavailable);
export const CardNeedsNewerCpu = card(states.needsNewerCpu);
export const CardNeedsDisc = card(states.needsDisc);
export const CardNotInstalled = card(states.notInstalled);
export const CardDownloading = card(states.downloading);
export const CardUnpacking = card(states.unpacking);
export const CardPreparingFiles = card(states.preparingFiles);
export const CardNeedsFiles = card(states.needsFiles);
export const CardReady = card(states.ready);
export const CardReadyPlayingWithEmissary = card(states.ready, { playWith: true });
export const CardFirstVisitGlows = card(states.notInstalled, { glow: true });
export const CardUpdateAvailable = card(states.updateAvailable);
export const CardUpdateStagedWhilePlaying = card(states.staged, { playWith: true, gameOpen: true });
export const CardError = card(states.error);
export const CardReleaseWithoutOnline = card(states.offlineOnly);

const choice =
  (value: "dolphin" | "emissary", state: EmissaryState | null, disabled = false) =>
  () =>
    (
      <div style={{ width: 640, padding: 16 }}>
        <PlayProjectPlusWithView
          value={value}
          emissary={state}
          disabled={disabled}
          disabledReason="Close Dolphin to change this setting"
          onChange={noop}
          onSetUp={noop}
        />
      </div>
    );

export const PlayWithDolphinNotInstalled = choice("dolphin", states.notInstalled);
export const PlayWithEmissaryReady = choice("emissary", states.ready);
export const PlayWithNeedsDisc = choice("dolphin", states.needsDisc);
export const PlayWithUnavailable = choice("dolphin", states.unavailable);
export const PlayWithNeedsNewerCpu = choice("emissary", states.needsNewerCpu);
export const PlayWithReleaseWithoutOnline = choice("emissary", states.offlineOnly);
export const PlayWithWhileGameOpen = choice("emissary", states.ready, true);

// Play while a newer release downloads first (EmissaryRecomp.prepareForPlay): the Play button.
export const PlayDownloadsTheUpdateFirst = () => (
  <div style={{ padding: 16 }}>
    <UpdatingButton fillPercent={0.43} phase="updateEmissary" />
  </div>
);

// Play with EmissaryRecomp chosen, Dolphin plays: the warning toast (ToastProvider's Alert), per reason.
const fallbacks: EmissaryFallback[] = [
  { reason: "noOnline" },
  { reason: "status", status: "needsFiles" },
  { reason: "status", status: "needsNewerCpu" },
  { reason: "updateFailed", message: "Could not download EmissaryRecomp: HTTP 503" },
];

export const PlayFellBackToDolphin = () => (
  <div style={{ display: "flex", flexDirection: "column", gap: 12, padding: 16 }}>
    {fallbacks.map((f, i) => (
      <Alert key={i} variant="standard" severity="warning" onClose={noop} sx={{ maxWidth: 500, width: "100%" }}>
        {emissaryFallbackText(f)}
      </Alert>
    ))}
  </div>
);

// Play with EmissaryRecomp chosen before it is set up: its popup (Project Punch's), per state.
const dialog = (state: EmissaryState) => () =>
  (
    <EmissaryDialogView
      open={true}
      state={state}
      onClose={noop}
      onGet={noop}
      onCancel={noop}
      onPlay={noop}
      onOpenRepo={noop}
    />
  );

export const DialogNotInstalled = dialog(states.notInstalled);
export const DialogDownloading = dialog(states.downloading);
export const DialogPreparingFiles = dialog(states.preparingFiles);
export const DialogReady = dialog(states.ready);

// The sidebar's set-up status while it downloads or extracts with Play set to it (open and folded).
export const SidebarStatus = () => (
  <div style={{ display: "flex", gap: 24, alignItems: "center", padding: 16 }}>
    <div style={{ width: 176 }}>
      <UpdatingButton fillPercent={0.41} label={AddonsSettingsMessages.downloadingEmissary()} />
    </div>
    <div style={{ width: 176 }}>
      <UpdatingButton fillPercent={0.37} label={AddonsSettingsMessages.extractingGameFiles()} />
    </div>
    <SetupRing phase={undefined} fillPercent={0.41} name={AddonsSettingsMessages.downloadingEmissary()} />
  </div>
);

// The sidebar's update while a newer release is out (use_emissary_update.ts): as the launcher's own, named Emissary;
// ready, then downloading (open and folded).
const emissaryUpdate = {
  currentVersion: "v0.7.6",
  newVersion: "v0.7.8",
  disabled: false,
  onClick: noop,
  title: undefined,
  product: AddonsSettingsMessages.emissaryShort(),
};

export const SidebarUpdate = () => (
  <div style={{ display: "flex", gap: 24, alignItems: "center", padding: 16 }}>
    <div style={{ width: 176 }}>
      <LauncherUpdateButton {...emissaryUpdate} />
    </div>
    <div style={{ width: 176 }}>
      <LauncherUpdateButton {...emissaryUpdate} downloadProgress={0.43} />
    </div>
    <LauncherUpdateRing update={{ ...emissaryUpdate, downloadProgress: undefined }} />
    <LauncherUpdateRing update={{ ...emissaryUpdate, downloadProgress: 0.43 }} />
  </div>
);
