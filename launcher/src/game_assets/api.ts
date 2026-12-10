/* eslint-disable import/no-default-export */
import {
  ipc_extractGameAssets,
  ipc_gameAssetsStateChangedEvent,
  ipc_getGameAssetsState,
  ipc_getGameCharacterIcons,
  ipc_getGameStageIcons,
} from "./ipc";
import type { GameAssetsApi } from "./types";

const gameAssetsApi: GameAssetsApi = {
  async getState() {
    const { result } = await ipc_getGameAssetsState.renderer!.trigger({});
    return result.state;
  },
  async extract() {
    const { result } = await ipc_extractGameAssets.renderer!.trigger({});
    return result.state;
  },
  async gameStageIcons(game) {
    const { result } = await ipc_getGameStageIcons.renderer!.trigger({ game });
    return result.stages;
  },
  async gameCharacterIcons(game) {
    const { result } = await ipc_getGameCharacterIcons.renderer!.trigger({ game });
    return result.characters;
  },
  onStateChange(handle) {
    const { destroy } = ipc_gameAssetsStateChangedEvent.renderer!.handle(async ({ state }) => {
      handle(state);
    });
    return destroy;
  },
};

export default gameAssetsApi;
