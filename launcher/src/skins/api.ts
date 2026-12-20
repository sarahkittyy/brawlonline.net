/* eslint-disable import/no-default-export */
import {
  ipc_skinsHdCancel,
  ipc_skinsHdInstall,
  ipc_skinsHdProgressEvent,
  ipc_skinsHdRemove,
  ipc_skinsHdState,
  ipc_skinsPreview,
  ipc_skinsSetCustomTextures,
  ipc_skinsSlotCount,
  ipc_skinsStopPreview,
} from "./ipc";
import type { SkinsApi } from "./types";

const skinsApi: SkinsApi = {
  async slotCount(kind) {
    const { result } = await ipc_skinsSlotCount.renderer!.trigger({ kind });
    return result.count;
  },
  async preview(req) {
    const { result } = await ipc_skinsPreview.renderer!.trigger({ req });
    return result.result;
  },
  async stopPreview() {
    await ipc_skinsStopPreview.renderer!.trigger({});
  },
  async hdTexturesState() {
    const { result } = await ipc_skinsHdState.renderer!.trigger({});
    return { ...result.state, progress: result.progress };
  },
  async installHdTextures() {
    await ipc_skinsHdInstall.renderer!.trigger({});
  },
  async cancelHdTextures() {
    await ipc_skinsHdCancel.renderer!.trigger({});
  },
  async removeHdTextures() {
    await ipc_skinsHdRemove.renderer!.trigger({});
  },
  async setCustomTextures(on) {
    await ipc_skinsSetCustomTextures.renderer!.trigger({ on });
  },
  onHdTexturesProgress(handle) {
    const { destroy } = ipc_skinsHdProgressEvent.renderer!.handle(async ({ progress }) => {
      handle(progress);
    });
    return destroy;
  },
};

export default skinsApi;
