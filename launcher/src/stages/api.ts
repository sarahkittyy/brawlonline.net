/* eslint-disable import/no-default-export */
import type { ListingItem } from "@skins/types";

import {
  ipc_stagesCancel,
  ipc_stagesInstall,
  ipc_stagesItem,
  ipc_stagesLibrary,
  ipc_stagesListing,
  ipc_stagesLook,
  ipc_stagesPreview,
  ipc_stagesRemove,
  ipc_stagesTurn,
} from "./ipc";
import type { StagesApi } from "./types";

const mod = (item: ListingItem) => ({
  id: item.id,
  name: item.name,
  author: item.author || undefined,
  picture: item.thumb ?? undefined,
});

const stagesApi: StagesApi = {
  async library() {
    const { result } = await ipc_stagesLibrary.renderer!.trigger({});
    return result;
  },
  async turn(sha256, on, layout) {
    const { result } = await ipc_stagesTurn.renderer!.trigger({ sha256, on, layout });
    return result;
  },
  async remove(sha256) {
    const { result } = await ipc_stagesRemove.renderer!.trigger({ sha256 });
    return result;
  },
  async listing(query, page) {
    const { result } = await ipc_stagesListing.renderer!.trigger({ ...query, page });
    return result.page;
  },
  async listingItem(id) {
    const { result } = await ipc_stagesItem.renderer!.trigger({ id });
    return result.item;
  },
  async look(item) {
    const { result } = await ipc_stagesLook.renderer!.trigger(mod(item));
    return result;
  },
  async install(item, shas) {
    const { result } = await ipc_stagesInstall.renderer!.trigger({ ...mod(item), shas });
    return result.installed;
  },
  async cancel(item) {
    await ipc_stagesCancel.renderer!.trigger({ id: item.id });
  },
  async preview(sha256, layout, looked) {
    const { result } = await ipc_stagesPreview.renderer!.trigger({ sha256, layout, looked });
    return result;
  },
};

export default stagesApi;
