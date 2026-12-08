/* eslint-disable import/no-default-export */
import {
  ipc_gamesCancel,
  ipc_gamesGetState,
  ipc_gamesInstall,
  ipc_gamesInstallRelease,
  ipc_gamesOnDisk,
  ipc_gamesOpenFolder,
  ipc_gamesRemove,
  ipc_gamesRemoveRelease,
  ipc_gamesState,
} from "./ipc";
import type { GamesService } from "./types";

const gamesApi: GamesService = {
  async getState(refresh = false) {
    const { result } = await ipc_gamesGetState.renderer!.trigger({ refresh });
    return result;
  },
  async install(id) {
    const { result } = await ipc_gamesInstall.renderer!.trigger({ id });
    if (!result.ok) {
      const err = new Error(result.message);
      (err as Error & { cancelled?: boolean }).cancelled = result.cancelled;
      throw err;
    }
    return result.state;
  },
  async installRelease(id, release, reason) {
    const { result } = await ipc_gamesInstallRelease.renderer!.trigger({ id, release, reason });
    if (!result.ok) {
      const err = new Error(result.message);
      (err as Error & { cancelled?: boolean }).cancelled = result.cancelled;
      throw err;
    }
    return result.state;
  },
  async cancel() {
    await ipc_gamesCancel.renderer!.trigger({});
  },
  async remove(id) {
    await ipc_gamesRemove.renderer!.trigger({ id });
  },
  async removeRelease(id, release) {
    await ipc_gamesRemoveRelease.renderer!.trigger({ id, release });
  },
  async onDisk() {
    const { result } = await ipc_gamesOnDisk.renderer!.trigger({});
    return result;
  },
  async openFolder(id) {
    await ipc_gamesOpenFolder.renderer!.trigger({ id });
  },
  onState(handle) {
    const { destroy } = ipc_gamesState.renderer!.handle(async (state) => handle(state));
    return destroy;
  },
};

export default gamesApi;
