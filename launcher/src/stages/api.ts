/* eslint-disable import/no-default-export */
import type { ListingItem } from "@skins/types";

import {
  ipc_stagesArt,
  ipc_stagesCancel,
  ipc_stagesChooseArt,
  ipc_stagesInstall,
  ipc_stagesItem,
  ipc_stagesLibrary,
  ipc_stagesListing,
  ipc_stagesLook,
  ipc_stagesPreview,
  ipc_stagesRemove,
  ipc_stagesTurn,
  ipc_stagesUploadArt,
} from "./ipc";
import type { StagesApi } from "./types";

const mod = (build: string, item: ListingItem) => ({
  build,
  id: item.id,
  name: item.name,
  author: item.author || undefined,
  picture: item.thumb ?? undefined,
});

const stagesApi: StagesApi = {
  async library(build) {
    const { result } = await ipc_stagesLibrary.renderer!.trigger({ build });
    return result;
  },
  async turn(build, sha256, on, layout) {
    const { result } = await ipc_stagesTurn.renderer!.trigger({ build, sha256, on, layout });
    return result;
  },
  async remove(build, sha256) {
    const { result } = await ipc_stagesRemove.renderer!.trigger({ build, sha256 });
    return result;
  },
  async listing(build, query, page) {
    const { result } = await ipc_stagesListing.renderer!.trigger({ build, ...query, page });
    return result.page;
  },
  async listingItem(build, id) {
    const { result } = await ipc_stagesItem.renderer!.trigger({ build, id });
    return result.item;
  },
  async look(build, item) {
    const { result } = await ipc_stagesLook.renderer!.trigger(mod(build, item));
    return result;
  },
  async install(build, item, shas) {
    const { result } = await ipc_stagesInstall.renderer!.trigger({ ...mod(build, item), shas });
    return result.installed;
  },
  async cancel(item) {
    await ipc_stagesCancel.renderer!.trigger({ id: item.id });
  },
  async art(build, layout) {
    const { result } = await ipc_stagesArt.renderer!.trigger({ build, layout });
    return result;
  },
  async chooseArt(build, of, from) {
    const { result } = await ipc_stagesChooseArt.renderer!.trigger({ build, of, from });
    return result;
  },
  async uploadArt(build, of, path) {
    const { result } = await ipc_stagesUploadArt.renderer!.trigger({ build, of, path });
    return result;
  },
  async preview(build, sha256, layout, looked) {
    const { result } = await ipc_stagesPreview.renderer!.trigger({ build, sha256, layout, looked });
    return result;
  },
};

export default stagesApi;
