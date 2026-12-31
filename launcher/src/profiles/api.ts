/* eslint-disable import/no-default-export */
import {
  ipc_profilesCancel,
  ipc_profilesCreate,
  ipc_profilesExport,
  ipc_profilesExportAbout,
  ipc_profilesImport,
  ipc_profilesLook,
  ipc_profilesProgressEvent,
  ipc_profilesRemove,
  ipc_profilesRename,
  ipc_profilesState,
  ipc_profilesSwitch,
} from "./ipc";
import type { ProfilesApi } from "./types";

const profilesApi: ProfilesApi = {
  async state() {
    const { result } = await ipc_profilesState.renderer!.trigger({});
    return result;
  },
  async create(from) {
    const { result } = await ipc_profilesCreate.renderer!.trigger({ from });
    return result;
  },
  async switchTo(id) {
    const { result } = await ipc_profilesSwitch.renderer!.trigger({ id });
    return result;
  },
  async rename(id, name) {
    const { result } = await ipc_profilesRename.renderer!.trigger({ id, name });
    return result;
  },
  async remove(id) {
    const { result } = await ipc_profilesRemove.renderer!.trigger({ id });
    return result;
  },
  async exportAbout(id) {
    const { result } = await ipc_profilesExportAbout.renderer!.trigger({ id });
    return result;
  },
  async exportTo(id, parts, files) {
    const { result } = await ipc_profilesExport.renderer!.trigger({ id, parts, files });
    return result.path;
  },
  async look(path) {
    const { result } = await ipc_profilesLook.renderer!.trigger({ path });
    return result.profile;
  },
  async importFrom(path, parts, name) {
    const { result } = await ipc_profilesImport.renderer!.trigger({ path, parts, name });
    return result.imported;
  },
  async cancelImport() {
    await ipc_profilesCancel.renderer!.trigger({});
  },
  onProgress(handle) {
    const { destroy } = ipc_profilesProgressEvent.renderer!.handle(async (progress) => handle(progress));
    return destroy;
  },
};

export default profilesApi;
