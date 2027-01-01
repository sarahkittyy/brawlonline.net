/**
 * The playback Dolphin's seek bar, the launcher's side (`<comm>.overlay.json`, Core/Rollback/ReplayPlayback.h):
 * the launcher's colour for the bar's played part, and clip mode's Render (w/ Music) / Render (No Music): Dolphin
 * asks (status `renderRequests`), this queues the render as the Highlights tab's Render does (the clip is a Manual Clip by
 * then; a star's highlight playing has Render too, named from the replay's highlight), and the render's progress
 * shows in the game, at its top right.
 *
 * The netplay game's room watch (a room's game watched while sitting out) has the same Clip and Render: its asks come
 * as statuses of ROOM_WATCH_INSTANCE_ID (dolphin_base's room_watch_files.rs), and its seek bar gets this overlay too.
 *
 * Play from here (the playback Dolphin only): while a replay plays that Training Mode can play, the overlay says so
 * (`training`), and the button's ask (status `trainingRequest`) starts Training Mode there, as Practice in Training does.
 *
 * Mounted once for the whole window (app/create.tsx).
 */
import { gameOfBuild } from "@common/game_stages";
import type {
  DolphinService,
  PlaybackOverlayFile,
  PlaybackOverlayToast,
  RenderJobInfo,
  ReplayPlaybackStatus,
} from "@dolphin/types";
import { DolphinEventType, DolphinLaunchType, ROOM_WATCH_INSTANCE_ID } from "@dolphin/types";
import type { HighlightPlayer } from "@replays/highlights/types";
import { useEffect, useRef } from "react";

import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { useSettingsStore } from "@/lib/hooks/use_settings";
import { ProjectPunchMessages } from "@/lib/project_punch/project_punch.messages";
import { usePracticeInTraining } from "@/lib/project_punch/use_practice_in_training";
import { loadGameCharacterIcons } from "@/lib/utils";
import { HighlightListMessages as Messages } from "@/pages/replays/replay_file_stats/highlights/highlight_list.messages";
import { renderStatusText } from "@/pages/replays/replay_file_stats/highlights/render_jobs";
import { clipVideoName, replayDateOf } from "@/pages/replays/replay_file_stats/highlights/render_names";
import { useServices } from "@/services";
import { clipColorOf } from "@/styles/theme_color";

import type { RenderAsk } from "./playback_overlay";
import { clipLength, cssColorToHex, findClip, findHighlight, trainingReplayOf } from "./playback_overlay";

/** How often the launcher's colour is looked at (the theme can change while Dolphin is open). */
const ACCENT_POLL_MS = 1000;
/** How long a render's clip may take to be kept as a Manual Clip (a spectated game is copied first). */
const CLIP_WAIT_MS = 20_000;
/** How many of this run's in-game renders the overlay file has (a star's row shows its own). */
const MAX_KEPT = 24;
/** How long a finished render stays in the game. */
const DONE_SHOWN_MS = 6000;
/** How long the game says Training Mode is starting, once its game was started (its window comes up). */
const TRAINING_SHOWN_MS = 3000;

/** The launcher's accent colour as the page has it now (`--accent-primary`). */
function currentAccent(): string | null {
  const probe = document.createElement("span");
  probe.style.color = "var(--accent-primary)";
  probe.style.display = "none";
  document.body.appendChild(probe);
  const color = getComputedStyle(probe).color;
  probe.remove();
  return cssColorToHex(color);
}

/** A render job as the game shows it. */
export function toastOf(job: RenderJobInfo, ask: RenderAsk, label: string, toast: boolean): PlaybackOverlayToast {
  const state: PlaybackOverlayToast["state"] =
    job.state === "done"
      ? "done"
      : job.state === "error" || job.state === "cancelled"
      ? "error"
      : job.state === "rendering"
      ? "rendering"
      : "queued";
  return {
    id: job.jobId,
    path: ask.path,
    startFrame: ask.startFrame,
    endFrame: ask.endFrame,
    label,
    text: renderStatusText(job),
    progress: job.progress,
    state,
    toast,
    folder: job.state === "done" && !!job.output,
  };
}

type TrainingAsk = NonNullable<ReplayPlaybackStatus["trainingRequest"]>;

type Tracked = { ask: RenderAsk; label: string; job: RenderJobInfo | null; doneAt: number | null };

export const usePlaybackOverlay = () => {
  const { dolphinService, replayService } = useServices();
  const { renderHighlights } = useDolphinActions(dolphinService);
  const renderRef = useRef(renderHighlights);
  renderRef.current = renderHighlights;
  const practiceInTraining = usePracticeInTraining();
  const practiceRef = useRef(practiceInTraining);
  practiceRef.current = practiceInTraining;
  const replayRef = useRef(replayService);
  replayRef.current = replayService;

  useEffect(() => {
    let accent: string | null = null;
    let lastSent = "";
    // Renders asked for in each game's run (its seqs start at 1 again in the next one): the playback Dolphin's, and
    // room watch's per run of the netplay game; and the last folder button followed of each.
    const handled = new Map<string, Set<number>>();
    const shownSeq = new Map<string, number>();
    const tracked = new Map<string, Tracked>();
    // Play from here: the replay playing when Training Mode can play it, the last ask followed, and the line shown
    // while its game starts.
    let training: string | null = null;
    let trainingSeq = 0;
    let trainingToast: PlaybackOverlayToast | null = null;
    let alive = true;

    // Every render asked for from the game in this launcher run (a star's row shows its state), the
    // newest MAX_KEPT; a finished one shows at the top right for DONE_SHOWN_MS.
    const send = () => {
      const now = Date.now();
      const toasts: PlaybackOverlayToast[] = [];
      for (const t of tracked.values()) {
        if (t.job) {
          toasts.push(toastOf(t.job, t.ask, t.label, t.doneAt == null || now - t.doneAt < DONE_SHOWN_MS));
        }
      }
      const overlay: PlaybackOverlayFile = {
        ...(accent ? { accent, clip: clipColorOf(accent) } : {}),
        toasts: [...toasts.slice(-MAX_KEPT), ...(trainingToast ? [trainingToast] : [])],
        ...(training ? { training } : {}),
      };
      const text = JSON.stringify(overlay);
      if (text !== lastSent) {
        lastSent = text;
        void sendOverlay(dolphinService, overlay);
      }
    };

    const tick = () => {
      const a = currentAccent();
      if (a !== accent) {
        accent = a;
      }
      send();
    };
    tick();
    const timer = setInterval(tick, ACCENT_POLL_MS);

    const render = async (ask: RenderAsk) => {
      // The clip as the launcher keeps it (manual_clips.ts): its file (a spectated game's copy) and players. Clip
      // mode's is being kept now; a star's (`clip: false`) is a Manual Clip already, or one of the replay's highlights.
      const until = Date.now() + CLIP_WAIT_MS;
      let clip = findClip(useSettingsStore.getState().settings.manualClips, ask);
      while (!clip && ask.clip !== false && alive && Date.now() < until) {
        await new Promise((resolve) => setTimeout(resolve, 250));
        clip = findClip(useSettingsStore.getState().settings.manualClips, ask);
      }
      const path = clip?.path ?? ask.path;
      let name = [replayDateOf(path), "Clip"].filter(Boolean).join(" ");
      if (clip) {
        // (No icon of the game may have been shown yet: the characters' names come with them.)
        await loadGameCharacterIcons(gameOfBuild(clip.gameBuild));
        const players = new Map<number, HighlightPlayer>(clip.players.map((p) => [p.port, p]));
        name = clipVideoName(
          { kind: "manual", startFrame: ask.startFrame, endFrame: ask.endFrame, savedAt: clip.savedAt },
          players,
          path,
          gameOfBuild(clip.gameBuild),
        );
      } else if (ask.clip === false) {
        const found = await replayRef.current.getHighlights(path).catch(() => null);
        const row = found ? findHighlight(found, ask) : null;
        if (found && row) {
          await loadGameCharacterIcons(gameOfBuild(found.gameBuild));
          name = clipVideoName(row, new Map(found.players.map((p) => [p.port, p])), path, gameOfBuild(found.gameBuild));
        }
      }
      const label = ask.label || Messages.manualClip(clipLength(ask.startFrame, ask.endFrame));
      const jobs = await renderRef.current({
        items: [{ path, startFrame: ask.startFrame, endFrame: ask.endFrame }],
        names: [name],
        music: ask.music,
        combo: false,
      });
      for (const job of jobs ?? []) {
        tracked.set(job.jobId, { ask, label, job, doneAt: null });
      }
      send();
    };

    const playFromHere = async ({ seq, path, frame, port }: TrainingAsk) => {
      const toast: PlaybackOverlayToast = {
        id: `training-${seq}`,
        path,
        startFrame: frame,
        endFrame: frame,
        label: ProjectPunchMessages.buttonTooltip(),
        text: ProjectPunchMessages.starting(),
        progress: 0,
        state: "queued",
        toast: true,
        folder: false,
      };
      trainingToast = toast;
      send();
      const started = await practiceRef.current(path, { frame, port }).catch(() => false);
      if (started) {
        await new Promise((resolve) => setTimeout(resolve, TRAINING_SHOWN_MS));
      }
      if (trainingToast === toast) {
        trainingToast = null;
        if (alive) {
          send();
        }
      }
    };

    const offStatus = dolphinService.onEvent(DolphinEventType.PLAYBACK_STATUS, ({ instanceId, status }) => {
      if (instanceId !== "playback" && instanceId !== ROOM_WATCH_INSTANCE_ID) {
        return;
      }
      const run = instanceId === "playback" ? instanceId : `${instanceId}|${status.run ?? ""}`;
      let asked = handled.get(run);
      if (!asked) {
        asked = new Set();
        handled.set(run, asked);
      }
      for (const ask of status.renderRequests ?? []) {
        if (!ask || !Number.isFinite(ask.seq) || asked.has(ask.seq) || typeof ask.path !== "string") {
          continue;
        }
        asked.add(ask.seq);
        void render(ask).catch(() => undefined);
      }
      if (instanceId === "playback") {
        const replay = trainingReplayOf(status);
        if (replay !== training) {
          training = replay;
          send();
        }
        const ask = status.trainingRequest;
        if (ask && Number.isFinite(ask.seq) && ask.seq > trainingSeq) {
          trainingSeq = ask.seq;
          // (One start at a time: a click while it starts is the same wish.)
          if (!trainingToast) {
            void playFromHere(ask);
          }
        }
      }
      // A finished render's folder button.
      const show = status.showRender;
      if (show && Number.isFinite(show.seq) && show.seq > (shownSeq.get(run) ?? 0)) {
        shownSeq.set(run, show.seq);
        const output = tracked.get(show.id)?.job?.output;
        if (output) {
          window.launcher.shell.showItemInFolder(output);
        }
      }
    });
    const offProgress = dolphinService.onEvent(DolphinEventType.RENDER_PROGRESS, ({ job }) => {
      const t = tracked.get(job.jobId);
      if (!t) {
        return;
      }
      t.job = job;
      if ((job.state === "done" || job.state === "error" || job.state === "cancelled") && t.doneAt == null) {
        t.doneAt = Date.now();
      }
      send();
    });
    // A new playback Dolphin counts its requests from 1 again.
    const offClosed = dolphinService.onEvent(DolphinEventType.CLOSED, (event) => {
      if (
        event.dolphinType === DolphinLaunchType.PLAYBACK &&
        "instanceId" in event &&
        event.instanceId === "playback"
      ) {
        handled.delete("playback");
        shownSeq.delete("playback");
        training = null;
        trainingSeq = 0;
        send();
      }
    });
    return () => {
      alive = false;
      clearInterval(timer);
      offStatus();
      offProgress();
      offClosed();
    };
  }, [dolphinService]);
};

async function sendOverlay(dolphinService: DolphinService, overlay: PlaybackOverlayFile) {
  try {
    await dolphinService.setPlaybackOverlay(overlay);
  } catch {
    // (No playback Dolphin, or it closed meanwhile: the next one gets it when it starts.)
  }
}
