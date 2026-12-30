/* eslint-disable import/no-default-export */
import {
  ipc_musicAddedEvent,
  ipc_musicArt,
  ipc_musicChange,
  ipc_musicImport,
  ipc_musicInstall,
  ipc_musicLastStock,
  ipc_musicListing,
  ipc_musicOutline,
  ipc_musicPlay,
  ipc_musicPlaylist,
  ipc_musicRemove,
  ipc_musicSong,
  ipc_musicSongs,
  ipc_musicStart,
  ipc_musicState,
  ipc_musicStop,
  ipc_musicTake,
  ipc_musicUndo,
  ipc_musicVolume,
} from "./ipc";
import type { MusicApi } from "./types";

const musicApi: MusicApi = {
  async state(build) {
    const { result } = await ipc_musicState.renderer!.trigger({ build });
    return result;
  },
  async change(build, change) {
    const { result } = await ipc_musicChange.renderer!.trigger({ build, change });
    return result;
  },
  async undo(build) {
    const { result } = await ipc_musicUndo.renderer!.trigger({ build });
    return result;
  },
  async art(build) {
    const { result } = await ipc_musicArt.renderer!.trigger({ build });
    return result;
  },
  async importSongs(paths) {
    const { result } = await ipc_musicImport.renderer!.trigger({ paths });
    return result;
  },
  async cardSongs(build) {
    const { result } = await ipc_musicSongs.renderer!.trigger({ build });
    return result.songs;
  },
  async takeSong(build, key) {
    const { result } = await ipc_musicTake.renderer!.trigger({ build, key });
    return result;
  },
  onAdded(handle) {
    const { destroy } = ipc_musicAddedEvent.renderer!.handle(async ({ id }) => {
      handle(id);
    });
    return destroy;
  },
  async editSong(id, edit) {
    await ipc_musicSong.renderer!.trigger({ id, edit });
  },
  async outline(id) {
    const { result } = await ipc_musicOutline.renderer!.trigger({ id });
    return result.outline;
  },
  async setLastStock(id, path) {
    await ipc_musicLastStock.renderer!.trigger({ id, path });
  },
  async removeSong(id) {
    await ipc_musicRemove.renderer!.trigger({ id });
  },
  async changePlaylist(change) {
    const { result } = await ipc_musicPlaylist.renderer!.trigger({ change });
    return result;
  },
  async play(what) {
    const { result } = await ipc_musicPlay.renderer!.trigger(what);
    return result;
  },
  async listing() {
    const { result } = await ipc_musicListing.renderer!.trigger({});
    return result.items;
  },
  async install(id) {
    const { result } = await ipc_musicInstall.renderer!.trigger({ id });
    return result;
  },
  async start(sound) {
    const { result } = await ipc_musicStart.renderer!.trigger(sound);
    return result.played;
  },
  async setVolume(volume) {
    await ipc_musicVolume.renderer!.trigger({ volume });
  },
  async stop(no) {
    await ipc_musicStop.renderer!.trigger({ no });
  },
};

export default musicApi;
