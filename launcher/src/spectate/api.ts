/* eslint-disable import/no-default-export */
import {
  ipc_multiviewDragEnd,
  ipc_multiviewDragStart,
  ipc_multiviewGetState,
  ipc_multiviewOpen,
  ipc_multiviewStateChangedEvent,
  ipc_spectateGetState,
  ipc_spectateList,
  ipc_spectateSetAutoPlay,
  ipc_spectateSetAutoPlayGames,
  ipc_spectateStateChangedEvent,
  ipc_spectateStop,
  ipc_spectateWatch,
} from "./ipc";
import type { SpectateApi } from "./types";

const spectateApi: SpectateApi = {
  async list(uid) {
    const { result } = await ipc_spectateList.renderer!.trigger({ uid });
    return result.list;
  },
  async watch(uid, stream) {
    const { result } = await ipc_spectateWatch.renderer!.trigger({ uid, stream });
    return result.result;
  },
  async stop() {
    await ipc_spectateStop.renderer!.trigger({});
  },
  async getState() {
    const { result } = await ipc_spectateGetState.renderer!.trigger({});
    return result.state;
  },
  async setAutoPlay(on) {
    await ipc_spectateSetAutoPlay.renderer!.trigger({ on });
  },
  async setAutoPlayGames(games, modes) {
    await ipc_spectateSetAutoPlayGames.renderer!.trigger({ games: [...games], modes: [...modes] });
  },
  onStateChange(handle) {
    const { destroy } = ipc_spectateStateChangedEvent.renderer!.handle(async ({ state }) => {
      handle(state);
    });
    return destroy;
  },
  async openMultiview() {
    await ipc_multiviewOpen.renderer!.trigger({});
  },
  async multiviewDragStart(uid, stream, mouse) {
    const { result } = await ipc_multiviewDragStart.renderer!.trigger({ uid, stream, mouse });
    return result.open;
  },
  async multiviewDragEnd(drop, lost) {
    const { result } = await ipc_multiviewDragEnd.renderer!.trigger({ drop, lost });
    return result.cell;
  },
  async getMultiviewState() {
    const { result } = await ipc_multiviewGetState.renderer!.trigger({});
    return result.state;
  },
  onMultiviewStateChange(handle) {
    const { destroy } = ipc_multiviewStateChangedEvent.renderer!.handle(async ({ state }) => {
      handle(state);
    });
    return destroy;
  },
};

export default spectateApi;
