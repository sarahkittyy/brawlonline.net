import type { DolphinManager } from "@dolphin/manager";
import { app } from "electron";
import electronLog from "electron-log";
import { readFile } from "fs/promises";
import path from "path";

import { hdTexturesState, installHdTextures, removeHdTextures, setCustomTextures } from "./hd_textures";
import {
  ipc_skinsHdCancel,
  ipc_skinsHdInstall,
  ipc_skinsHdProgressEvent,
  ipc_skinsHdRemove,
  ipc_skinsHdState,
  ipc_skinsPreview,
  ipc_skinsSetCustomTextures,
  ipc_skinsSlotCount,
} from "./ipc";
import { SkinPreviewService } from "./preview_service";
import type { HdTexturesProgress } from "./types";

const log = electronLog.scope("skins");

export default function setupSkinsIpc({ dolphinManager }: { dolphinManager: DolphinManager }) {
  const previews = new SkinPreviewService({
    folder: path.join(app.getPath("userData"), "skins"),
    card: () => path.join(dolphinManager.netplayUserFolder(), "Wii", "sd.raw"),
    launch: (overlay) => dolphinManager.launchSkinPreviewDolphin(overlay),
    renderBusy: () => dolphinManager.renderBusy(),
  });
  app.on("will-quit", () => void previews.close());

  ipc_skinsSlotCount.main!.handle(async ({ kind }) => {
    const count = await previews.slotCount(kind).catch((err) => {
      log.warn(`Could not read the costumes of ${kind}: ${err}`);
      return 0;
    });
    return { count };
  });

  ipc_skinsPreview.main!.handle(async ({ req }) => {
    try {
      const video = await previews.preview(req);
      return { result: { ok: true as const, video: new Uint8Array(await readFile(video)) } };
    } catch (err) {
      const error = err instanceof Error ? err.message : String(err);
      log.warn(`Preview of ${JSON.stringify(req)} failed: ${error}`);
      return { result: { ok: false as const, error } };
    }
  });

  let progress: HdTexturesProgress = { state: "idle", current: 0, total: 0 };
  let abort: AbortController | null = null;
  const setProgress = (next: HdTexturesProgress) => {
    progress = next;
    void ipc_skinsHdProgressEvent.main!.trigger({ progress });
  };

  ipc_skinsHdState.main!.handle(async () => ({
    state: await hdTexturesState(dolphinManager.netplayUserFolder()),
    progress,
  }));

  ipc_skinsHdInstall.main!.handle(async () => {
    if (abort) {
      return { success: true };
    }
    const controller = new AbortController();
    abort = controller;
    setProgress({ state: "installing", current: 0, total: 0 });
    let last = 0;
    void installHdTextures(dolphinManager.netplayUserFolder(), {
      signal: controller.signal,
      onProgress: (current, total) => {
        if (current === total || Date.now() - last > 250) {
          last = Date.now();
          setProgress({ state: "installing", current, total });
        }
      },
    })
      .then(() => {
        log.info("Installed the Project+ HD textures");
        setProgress({ state: "idle", current: 0, total: 0 });
      })
      .catch((err) => {
        const cancelled = controller.signal.aborted;
        log.warn(`HD textures: ${cancelled ? "cancelled" : err}`);
        setProgress(
          cancelled
            ? { state: "idle", current: 0, total: 0 }
            : { state: "error", current: 0, total: 0, error: err instanceof Error ? err.message : String(err) },
        );
      })
      .finally(() => {
        if (abort === controller) {
          abort = null;
        }
      });
    return { success: true };
  });

  ipc_skinsHdCancel.main!.handle(async () => {
    abort?.abort();
    return { success: true };
  });

  ipc_skinsHdRemove.main!.handle(async () => {
    abort?.abort();
    await removeHdTextures(dolphinManager.netplayUserFolder());
    return { success: true };
  });

  ipc_skinsSetCustomTextures.main!.handle(async ({ on }) => {
    await setCustomTextures(dolphinManager.netplayUserFolder(), on);
    return { success: true };
  });
}
