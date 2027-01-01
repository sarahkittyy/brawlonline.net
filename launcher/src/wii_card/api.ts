/* eslint-disable import/no-default-export */
import {
  ipc_wiiCardAbout,
  ipc_wiiCardCancel,
  ipc_wiiCardDrives,
  ipc_wiiCardFormat,
  ipc_wiiCardMake,
  ipc_wiiCardProgressEvent,
} from "./ipc";
import type { WiiCardApi } from "./types";

const wiiCardApi: WiiCardApi = {
  async about(account) {
    const { result } = await ipc_wiiCardAbout.renderer!.trigger({ account });
    return result;
  },
  async drives() {
    const { result } = await ipc_wiiCardDrives.renderer!.trigger({});
    return result.drives;
  },
  async format(folder) {
    const { result } = await ipc_wiiCardFormat.renderer!.trigger({ folder });
    return result.format;
  },
  async make(options) {
    const { result } = await ipc_wiiCardMake.renderer!.trigger(options);
    return result;
  },
  async cancel() {
    await ipc_wiiCardCancel.renderer!.trigger({});
  },
  onProgress(handle) {
    const { destroy } = ipc_wiiCardProgressEvent.renderer!.handle(async ({ progress }) => handle(progress));
    return destroy;
  },
};

export default wiiCardApi;
