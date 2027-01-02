/* eslint-disable import/no-default-export */
import {
  ipc_skinsAboutMod,
  ipc_skinsBuildOnline,
  ipc_skinsBuilds,
  ipc_skinsCheckFile,
  ipc_skinsClearCache,
  ipc_skinsDisk,
  ipc_skinsFallback,
  ipc_skinsHdCancel,
  ipc_skinsHdInstall,
  ipc_skinsHdProgressEvent,
  ipc_skinsHdRemove,
  ipc_skinsHdSet,
  ipc_skinsHdState,
  ipc_skinsImportLink,
  ipc_skinsLibrary,
  ipc_skinsLibraryClear,
  ipc_skinsLibraryEnable,
  ipc_skinsLibraryImport,
  ipc_skinsLibraryPictures,
  ipc_skinsLibraryRemove,
  ipc_skinsListing,
  ipc_skinsListingCancel,
  ipc_skinsListingDownloads,
  ipc_skinsListingInstall,
  ipc_skinsListingItem,
  ipc_skinsListingLook,
  ipc_skinsListingProgressEvent,
  ipc_skinsPictureReset,
  ipc_skinsPicturesCancel,
  ipc_skinsPictureSet,
  ipc_skinsPicturesMadeEvent,
  ipc_skinsPicturesMake,
  ipc_skinsPreview,
  ipc_skinsReplace,
  ipc_skinsReplaceSlots,
  ipc_skinsSlotCount,
  ipc_skinsStopPreview,
  ipc_skinsTextureRemove,
  ipc_skinsTextures,
  ipc_skinsTextureSet,
  ipc_skinsThumbReadyEvent,
  ipc_skinsThumbs,
  ipc_skinsTurn,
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
  async hdTextures() {
    const { result } = await ipc_skinsHdState.renderer!.trigger({});
    return result.packs;
  },
  async installHdTextures(build) {
    await ipc_skinsHdInstall.renderer!.trigger({ build });
  },
  async cancelHdTextures(build) {
    await ipc_skinsHdCancel.renderer!.trigger({ build });
  },
  async removeHdTextures(build) {
    await ipc_skinsHdRemove.renderer!.trigger({ build });
  },
  async setHdTextures(build, on) {
    await ipc_skinsHdSet.renderer!.trigger({ build, on });
  },
  async texturePacks() {
    const { result } = await ipc_skinsTextures.renderer!.trigger({});
    return result.packs;
  },
  async setTexturePack({ folder, name }, on) {
    await ipc_skinsTextureSet.renderer!.trigger({ folder, name, on });
  },
  async removeTexturePack({ folder, name }) {
    await ipc_skinsTextureRemove.renderer!.trigger({ folder, name });
  },
  onHdTexturesProgress(handle) {
    const { destroy } = ipc_skinsHdProgressEvent.renderer!.handle(async ({ build, progress }) => {
      handle(build, progress);
    });
    return destroy;
  },
  async library() {
    const { result } = await ipc_skinsLibrary.renderer!.trigger({});
    return result;
  },
  async importFiles(paths, build, tab) {
    const { result } = await ipc_skinsLibraryImport.renderer!.trigger({ paths, build, tab });
    const { result: skins, ...others } = result;
    return { ...skins, ...others };
  },
  async enableSkin(sha256, on) {
    const { result } = await ipc_skinsLibraryEnable.renderer!.trigger({ sha256, on });
    return result;
  },
  async removeSkin(sha256) {
    const { result } = await ipc_skinsLibraryRemove.renderer!.trigger({ sha256 });
    return result;
  },
  async builds() {
    const { result } = await ipc_skinsBuilds.renderer!.trigger({});
    return result.builds;
  },
  async buildOnline(build) {
    const { result } = await ipc_skinsBuildOnline.renderer!.trigger({ build });
    return result;
  },
  async replaceSlots(sha256, build) {
    const { result } = await ipc_skinsReplaceSlots.renderer!.trigger({ sha256, build });
    return result.slots;
  },
  async replaceCostume(sha256, build, on, no) {
    const { result } = await ipc_skinsReplace.renderer!.trigger({ sha256, build, on, no });
    return result;
  },
  async setFallback(sha256, slot) {
    const { result } = await ipc_skinsFallback.renderer!.trigger({ sha256, slot });
    return result;
  },
  async turnSkins(shas, build, on) {
    const { result } = await ipc_skinsTurn.renderer!.trigger({ shas, build, on });
    return result;
  },
  async removeSkins(shas) {
    const { result } = await ipc_skinsLibraryClear.renderer!.trigger({ shas });
    return result;
  },
  async skinPictures(shas, looked) {
    const { result } = await ipc_skinsLibraryPictures.renderer!.trigger({ shas, looked });
    return result.pictures;
  },
  async setPicture(sha256, kind, path) {
    const { result } = await ipc_skinsPictureSet.renderer!.trigger({ sha256, kind, path });
    return result;
  },
  async resetPicture(sha256, kind) {
    const { result } = await ipc_skinsPictureReset.renderer!.trigger({ sha256, kind });
    return result;
  },
  async makePictures(wanted, auto) {
    await ipc_skinsPicturesMake.renderer!.trigger({ wanted, auto });
  },
  async cancelPictures(wanted) {
    await ipc_skinsPicturesCancel.renderer!.trigger({ wanted });
  },
  onPicturesMade(handle) {
    const { destroy } = ipc_skinsPicturesMadeEvent.renderer!.handle(async ({ sha256, made }) => {
      handle(sha256, made);
    });
    return destroy;
  },
  async disk() {
    const { result } = await ipc_skinsDisk.renderer!.trigger({});
    return result;
  },
  async clearCache() {
    await ipc_skinsClearCache.renderer!.trigger({});
  },
  async listing(query, page) {
    const { result } = await ipc_skinsListing.renderer!.trigger({ ...query, page });
    return result.page;
  },
  async listingDownloads(ids) {
    const { result } = await ipc_skinsListingDownloads.renderer!.trigger({ ids });
    return result.downloads;
  },
  async aboutMod(id) {
    const { result } = await ipc_skinsAboutMod.renderer!.trigger({ id });
    return result.about;
  },
  async listingItem(id) {
    const { result } = await ipc_skinsListingItem.renderer!.trigger({ id });
    return result.item;
  },
  async checkFile(path) {
    const { result } = await ipc_skinsCheckFile.renderer!.trigger({ path });
    return result;
  },
  async lookAtListing(item) {
    const { result } = await ipc_skinsListingLook.renderer!.trigger({
      id: item.id,
      name: item.name,
      author: item.author || undefined,
    });
    return result;
  },
  async installListing(item, shas) {
    const { result } = await ipc_skinsListingInstall.renderer!.trigger({
      id: item.id,
      name: item.name,
      author: item.author || undefined,
      shas,
    });
    return result.result;
  },
  async cancelListing(item) {
    await ipc_skinsListingCancel.renderer!.trigger({ id: item.id });
  },
  onListingProgress(handle) {
    const { destroy } = ipc_skinsListingProgressEvent.renderer!.handle(async ({ source, id, progress }) => {
      handle(source, id, progress);
    });
    return destroy;
  },
  async importLink(url, build, tab) {
    const { result } = await ipc_skinsImportLink.renderer!.trigger({ url, build, tab });
    const { result: skins, ...others } = result;
    return { ...skins, ...others };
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
};

export default skinsApi;
