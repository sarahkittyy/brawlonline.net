/* eslint-disable import/no-default-export */
import {
  ipc_skinsApprove,
  ipc_skinsCacheClear,
  ipc_skinsCacheState,
  ipc_skinsHdCancel,
  ipc_skinsHdInstall,
  ipc_skinsHdProgressEvent,
  ipc_skinsHdRemove,
  ipc_skinsHdState,
  ipc_skinsImportLink,
  ipc_skinsLibrary,
  ipc_skinsLibraryEnable,
  ipc_skinsLibraryImport,
  ipc_skinsLibraryPicture,
  ipc_skinsLibraryRemove,
  ipc_skinsListing,
  ipc_skinsListingInstall,
  ipc_skinsPreview,
  ipc_skinsRequest,
  ipc_skinsRequestReject,
  ipc_skinsRequests,
  ipc_skinsSetCustomTextures,
  ipc_skinsSlotCount,
  ipc_skinsStopPreview,
  ipc_skinsThumbReadyEvent,
  ipc_skinsThumbs,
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
  async library() {
    const { result } = await ipc_skinsLibrary.renderer!.trigger({});
    return result;
  },
  async importSkins(paths) {
    const { result } = await ipc_skinsLibraryImport.renderer!.trigger({ paths });
    return result.result;
  },
  async enableSkin(sha256, on) {
    const { result } = await ipc_skinsLibraryEnable.renderer!.trigger({ sha256, on });
    return result;
  },
  async removeSkin(sha256) {
    const { result } = await ipc_skinsLibraryRemove.renderer!.trigger({ sha256 });
    return result;
  },
  async skinPicture(sha256, kind) {
    const { result } = await ipc_skinsLibraryPicture.renderer!.trigger({ sha256, kind });
    return result.url;
  },
  async listing(kind, page, sort, source) {
    const { result } = await ipc_skinsListing.renderer!.trigger({ kind, page, sort, source });
    return result.page;
  },
  async installListing(item) {
    const { result } = await ipc_skinsListingInstall.renderer!.trigger({
      source: item.source,
      id: item.id,
      name: item.name,
      author: item.author || undefined,
    });
    return result.result;
  },
  async importLink(url) {
    const { result } = await ipc_skinsImportLink.renderer!.trigger({ url });
    return result.result;
  },
  async requestSkin(url, kind) {
    await ipc_skinsRequest.renderer!.trigger({ url, kind });
  },
  async requests() {
    const { result } = await ipc_skinsRequests.renderer!.trigger({});
    return result.requests;
  },
  async rejectRequest(id) {
    await ipc_skinsRequestReject.renderer!.trigger({ id });
  },
  async approve(url, id) {
    const { result } = await ipc_skinsApprove.renderer!.trigger({ url, id });
    return result;
  },
  async thumbnails(shas) {
    const { result } = await ipc_skinsThumbs.renderer!.trigger({ shas });
    return result.thumbs;
  },
  onThumbnail(handle) {
    const { destroy } = ipc_skinsThumbReadyEvent.renderer!.handle(async ({ sha256, url }) => {
      handle(sha256, url);
    });
    return destroy;
  },
  async cacheState() {
    const { result } = await ipc_skinsCacheState.renderer!.trigger({});
    return result;
  },
  async clearCache() {
    const { result } = await ipc_skinsCacheClear.renderer!.trigger({});
    return result;
  },
};

export default skinsApi;
