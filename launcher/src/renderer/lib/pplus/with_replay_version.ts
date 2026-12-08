// Plays replays on the Project+ release they were recorded on (docs/design/pplus-versions.md):
// main says what a request needs (ReplayPlayResult); this asks the player, shows the download and
// the card being made, and plays. Rendering goes through `withRenderVersion` the same way (with no
// "anyway": a clip is rendered on its own release or not at all).
import { buildCatalogRelease } from "@common/online_games";
import { pplusReleaseLabel } from "@common/pplus_releases";
import type {
  PPlusPrepareReason,
  RenderJobInfo,
  RenderResult,
  ReplayPlayChoice,
  ReplayPlayResult,
} from "@dolphin/types";

import { installGame, installGameRelease, useGames } from "@/lib/games/use_games";

import type { AskAnswer, VersionPurpose } from "./replay_version_dialog";
import {
  askForRelease,
  closeReleaseDialog,
  showReleaseError,
  showUnplayable,
  showWorking,
} from "./replay_version_dialog";
import { ReplayVersionDialogMessages as Messages } from "./replay_version_dialog.messages";
import { refreshPPlusVersions, usePPlusVersions } from "./use_pplus_versions";

type NeedsFiles = Extract<ReplayPlayResult, { status: "needs-files" }>;

/** The catalog's id of an unplayable replay's mod (Other Games has it to download), or null. */
const modCatalogId = (r: Extract<ReplayPlayResult, { status: "unplayable" }>): string | null =>
  (r.mod && r.game && buildCatalogRelease(r.game)?.catalogId) || null;

/**
 * Gets the mod an unplayable replay was played on: the catalog's release of it the replay names (an older one is
 * kept beside the game, for its replays), else the catalog's newest.
 */
async function downloadReplayMod(r: Extract<ReplayPlayResult, { status: "unplayable" }>, catalogId: string) {
  const release = r.game ? buildCatalogRelease(r.game)?.release ?? null : null;
  const newest = useGames.getState().state?.games.find((e) => e.game.id === catalogId)?.game.release;
  return release && release !== newest ? installGameRelease(catalogId, release) : installGame(catalogId);
}

/**
 * Gets `need.release` ready (asks first). Resolves to `ready`, `current`
 * (the player chose to play on the launcher's release), or `cancel`. `reason`: how main notes its
 * files came (Settings > Mod Versions' Download says "download").
 */
export async function ensureReplayRelease(
  need: Omit<NeedsFiles, "status">,
  purpose: VersionPurpose = "play",
  reason: PPlusPrepareReason = "replay",
): Promise<"ready" | "current" | "cancel"> {
  const { release, current } = need;
  for (;;) {
    const ask: AskAnswer = await askForRelease({ ...need, purpose });
    if (ask.action === "cancel") {
      closeReleaseDialog();
      return "cancel";
    }
    if (ask.action === "current") {
      closeReleaseDialog();
      return "current";
    }
    const importFrom = ask.action === "import" ? ask.path : undefined;
    for (;;) {
      showWorking({ release, current, purpose, importing: importFrom != null });
      const result = await window.electron.dolphin.preparePPlusRelease(release, importFrom, reason);
      void refreshPPlusVersions();
      if (result.ok) {
        closeReleaseDialog();
        return "ready";
      }
      const next = await showReleaseError({ release, current, purpose, code: result.code, message: result.message });
      if (next !== "retry") {
        closeReleaseDialog();
        return next === "current" && purpose === "play" ? "current" : "cancel";
      }
      // A folder that was not that release: back to the choice (download, or another folder).
      if (importFrom) {
        break;
      }
    }
  }
}

/**
 * Runs a play request (`call`, with the choice main should make) through the version checks.
 * Resolves to what was played, or null when the player cancelled.
 */
export async function withReplayVersion(
  call: (choice: ReplayPlayChoice) => Promise<ReplayPlayResult>,
  notify?: (message: string) => void,
): Promise<ReplayPlayResult | null> {
  let result = await call("auto");
  // (once: a replay of another release of the mod is still unplayable on the catalog's)
  let downloaded = false;
  for (let tries = 0; tries < 3; tries++) {
    if (result.status === "playing") {
      if (result.skipped > 0 && notify) {
        notify(
          result.release?.startsWith("mod:")
            ? Messages.skippedMod()
            : Messages.skipped(pplusReleaseLabel(result.release ?? usePPlusVersions.getState().current ?? "")),
        );
      }
      return result;
    }
    if (result.status === "unplayable") {
      const catalogId = modCatalogId(result);
      const next = await showUnplayable({
        release: result.release,
        current: result.current,
        purpose: "play",
        mod: result.mod,
        download: catalogId != null && !downloaded,
      });
      closeReleaseDialog();
      // A mod the catalog has: its download (the sidebar shows it), then the replay on it.
      if (next === "download" && catalogId) {
        downloaded = true;
        if (!(await downloadReplayMod(result, catalogId))) {
          return null; // installGame said why
        }
        result = await call("auto");
        continue;
      }
      if (next !== "current" || result.mod) {
        return null;
      }
      result = await call("current");
      continue;
    }
    const ready = await ensureReplayRelease(result, "play");
    if (ready === "cancel") {
      return null;
    }
    result = await call(ready === "current" ? "current" : "auto");
  }
  return result;
}

/**
 * Runs a render request (`call`) through the version checks: the releases its replays need are got
 * ready first (asked). Resolves to the jobs queued, or null when the player cancelled or a replay's
 * release can't be rendered.
 */
export async function withRenderVersion(
  call: (choice: ReplayPlayChoice) => Promise<RenderResult>,
): Promise<RenderJobInfo[] | null> {
  let result = await call("auto");
  let downloaded = false;
  // (One release at a time: a combo of replays from two older releases asks twice.)
  for (let tries = 0; tries < 4; tries++) {
    if (result.status === "queued") {
      return result.jobs;
    }
    if (result.status === "unplayable") {
      const catalogId = modCatalogId(result);
      const next = await showUnplayable({
        release: result.release,
        current: result.current,
        purpose: "render",
        mod: result.mod,
        download: catalogId != null && !downloaded,
      });
      closeReleaseDialog();
      downloaded ||= next === "download";
      if (next === "download" && catalogId && (await downloadReplayMod(result, catalogId))) {
        result = await call("auto");
        continue;
      }
      return null;
    }
    const ready = await ensureReplayRelease(result, "render");
    if (ready !== "ready") {
      return null;
    }
    result = await call("auto");
  }
  return null;
}
