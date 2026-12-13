// The Skins tab's previews (docs/design/skins.md §3): a fighter in one of its costumes, walking on a
// stage, rendered by the game itself into a short video. The render Dolphin plays a made-up replay
// (preview_replay.ts) with `"preview": true`; a costume file the card doesn't have (a skin being
// tried) goes in through a card overlay (card_overlay.ts), never into the card.
//
// Videos are kept in `<userData>/skins/previews`, named by what makes them (the replay, the file
// tried, the card's plugin build), so a costume seen once shows at once the next time.
import { Fat32Volume } from "@brawl_assets/fat32_writer";
import type { RenderDolphin } from "@dolphin/render_queue";
import type { ReplayPlaybackStatus } from "@dolphin/types";
import { createHash } from "crypto";
import electronLog from "electron-log";
import { mkdir, readdir, readFile, rename, stat, unlink, writeFile } from "fs/promises";
import path from "path";

import { writeCardOverlay } from "./card_overlay";
import { costumeFilePath, knowsFighter, masqPath, parseMasq } from "./costume_slots";
import { buildPreviewReplay, PREVIEW_CLIP, PREVIEW_STAGES } from "./preview_replay";
import type { SkinPreviewRequest } from "./types";

const log = electronLog.scope("skins/preview");

/** Project+'s folder on its card. */
const PPLUS_ROOT = "/Project+";
const POLL_MS = 250;
/** A preview whose Dolphin says nothing new for this long is given up (a boot that hangs). */
const STALL_MS = 90_000;
/** The videos kept (the oldest go). */
const MAX_VIDEOS = 200;
/** The largest costume file tried (P+'s biggest are about 3 MB). */
const MAX_FILE = 32 * 1024 * 1024;

export type PreviewDeps = {
  /** `<userData>/skins`. */
  folder: string;
  /** The launcher's Project+ card (the netplay User folder's `Wii/sd.raw`). */
  card(): string;
  /** The render Dolphin for a preview (DolphinManager.launchSkinPreviewDolphin). */
  launch(overlay: { key: string; write: (card: string) => Promise<string> } | null): RenderDolphin;
  /** A render runs: the render Dolphin is the queue's. */
  renderBusy(): boolean;
  sleep?: (ms: number) => Promise<void>;
  now?: () => number;
};

export class SkinPreviewService {
  private running: Promise<unknown> = Promise.resolve();
  private dolphin: RenderDolphin | null = null;
  private closeTimer: NodeJS.Timeout | null = null;

  constructor(private readonly deps: PreviewDeps) {}

  private get previews(): string {
    return path.join(this.deps.folder, "previews");
  }

  /** How many costumes a fighter has on the CSS (its Masquerade list on the launcher's card). */
  async slotCount(kind: number): Promise<number> {
    const file = masqPath(PPLUS_ROOT, kind);
    if (!file) {
      return 0;
    }
    const volume = await Fat32Volume.open(this.deps.card());
    try {
      return parseMasq(await volume.readFile(file)).length;
    } finally {
      await volume.close();
    }
  }

  /**
   * The preview video of `req` (a path), rendered now unless it was before. One at a time: a second
   * request waits for the first.
   */
  preview(req: SkinPreviewRequest): Promise<string> {
    const next = this.running.then(
      () => this.render(req),
      () => this.render(req),
    );
    this.running = next.catch(() => undefined);
    return next;
  }

  private async render(req: SkinPreviewRequest): Promise<string> {
    if (!knowsFighter(req.kind) || !Number.isInteger(req.slot) || req.slot < 0) {
      throw new Error("Unknown fighter or costume.");
    }
    const stage = PREVIEW_STAGES[0];
    const replay = buildPreviewReplay({ kind: req.kind, costume: req.slot, stage });
    let tried: { path: string; data: Buffer } | null = null;
    if (req.file) {
      const size = (await stat(req.file)).size;
      if (size > MAX_FILE) {
        throw new Error("That file is too large to be a costume.");
      }
      const target = await this.slotFile(req.kind, req.slot);
      tried = { path: target, data: await readFile(req.file) };
    }
    const card = await stat(this.deps.card());
    const key = createHash("sha256")
      .update(replay)
      .update(tried ? createHash("sha256").update(tried.data).digest() : Buffer.alloc(0))
      .update(tried?.path ?? "")
      // (The card's plugin and files: a preview of another card's costumes is made again.)
      .update(`${card.size}:${card.mtimeMs}`)
      .digest("hex")
      .slice(0, 24);
    const video = path.join(this.previews, `${key}.mp4`);
    if (
      await stat(video).then(
        (s) => s.size > 0,
        () => false,
      )
    ) {
      return video;
    }
    if (this.deps.renderBusy()) {
      throw new Error("A video is being made. Try again once it's done.");
    }
    await mkdir(this.previews, { recursive: true });
    const replayFile = path.join(this.previews, `${key}.brep`);
    await writeFile(replayFile, replay);
    const overlayFile = path.join(this.previews, `${key}.overlay`);
    const files = tried ? [tried] : [];
    const overlay = tried
      ? {
          key,
          write: async (cardPath: string) => {
            await writeCardOverlay(cardPath, files, overlayFile);
            return overlayFile;
          },
        }
      : null;
    try {
      await this.renderVideo(overlay, replayFile, video, key);
    } finally {
      await unlink(replayFile).catch(() => undefined);
      await unlink(overlayFile).catch(() => undefined);
    }
    void this.prune();
    return video;
  }

  /** The costume file a fighter's CSS slot loads (its Masquerade list). */
  private async slotFile(kind: number, slot: number): Promise<string> {
    const volume = await Fat32Volume.open(this.deps.card());
    try {
      const numbers = parseMasq(await volume.readFile(masqPath(PPLUS_ROOT, kind)!));
      const n = numbers[slot];
      const file = n === undefined ? null : costumeFilePath(PPLUS_ROOT, kind, n);
      if (!file) {
        throw new Error("That costume is not on the character select screen.");
      }
      return file;
    } finally {
      await volume.close();
    }
  }

  private async renderVideo(
    overlay: { key: string; write: (card: string) => Promise<string> } | null,
    replayFile: string,
    video: string,
    commandId: string,
  ): Promise<void> {
    const now = this.deps.now ?? Date.now;
    const sleep = this.deps.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
    if (this.closeTimer) {
      clearTimeout(this.closeTimer);
      this.closeTimer = null;
    }
    // (A Dolphin with another overlay, or none, starts again: DolphinManager compares its settings.)
    const dolphin = this.deps.launch(overlay);
    this.dolphin = dolphin;
    const part = `${video}.render.mp4`;
    await dolphin.play({
      mode: "render",
      output: part,
      height: 480,
      preview: true,
      commandId,
      queue: [{ path: replayFile, startFrame: PREVIEW_CLIP.startFrame, endFrame: PREVIEW_CLIP.endFrame }],
    });
    let lastText = "";
    let lastChange = now();
    try {
      for (;;) {
        if (!dolphin.isOpen()) {
          throw new Error("Dolphin closed while making the preview.");
        }
        const status: ReplayPlaybackStatus | null = await dolphin.readStatus();
        const text = JSON.stringify(status);
        if (text !== lastText) {
          lastText = text;
          lastChange = now();
        } else if (now() - lastChange > STALL_MS) {
          log.warn(`Preview stalled at ${text}`);
          throw new Error("The preview stopped making progress.");
        }
        if (status?.commandId === commandId) {
          if (status.state === "error") {
            throw new Error(status.error || "Dolphin could not make the preview.");
          }
          if (status.state === "ended") {
            break;
          }
        }
        await sleep(POLL_MS);
      }
      await rename(part, video);
    } catch (err) {
      await dolphin.close().catch(() => undefined);
      await unlink(part).catch(() => undefined);
      throw err;
    }
    // The Dolphin stays a while for the next costume, then goes.
    this.closeTimer = setTimeout(() => {
      this.closeTimer = null;
      if (this.dolphin === dolphin && !this.deps.renderBusy()) {
        void dolphin.close().catch((err) => log.warn(err));
      }
    }, 120_000);
  }

  private async prune(): Promise<void> {
    const names = (await readdir(this.previews).catch(() => [] as string[])).filter((n) => n.endsWith(".mp4"));
    if (names.length <= MAX_VIDEOS) {
      return;
    }
    const files = await Promise.all(
      names.map(async (n) => ({
        file: path.join(this.previews, n),
        at: (await stat(path.join(this.previews, n))).mtimeMs,
      })),
    );
    files.sort((a, b) => a.at - b.at);
    for (const f of files.slice(0, files.length - MAX_VIDEOS)) {
      await unlink(f.file).catch(() => undefined);
    }
  }

  /** Closes the preview's Dolphin (the launcher quits). */
  async close(): Promise<void> {
    if (this.closeTimer) {
      clearTimeout(this.closeTimer);
      this.closeTimer = null;
    }
    await this.dolphin?.close().catch(() => undefined);
  }
}
