/* eslint-disable import/no-default-export */
import {
  ipc_modsAddBuild,
  ipc_modsCardCodesets,
  ipc_modsCheckFiles,
  ipc_modsCheckGames,
  ipc_modsCheckRoomCards,
  ipc_modsCodeLists,
  ipc_modsConfigureControllers,
  ipc_modsDatabaseCodes,
  ipc_modsDismissError,
  ipc_modsEvent,
  ipc_modsEventGame,
  ipc_modsGetState,
  ipc_modsHashBuild,
  ipc_modsHasOnlineGame,
  ipc_modsHost,
  ipc_modsHostSet,
  ipc_modsImportSave,
  ipc_modsInspectFolder,
  ipc_modsJoin,
  ipc_modsJoinByCode,
  ipc_modsOnlineBuildOf,
  ipc_modsOpenSaveFolder,
  ipc_modsPlayOffline,
  ipc_modsPlayOnline,
  ipc_modsPlayOnlineGame,
  ipc_modsRefreshControllers,
  ipc_modsRemoveBuild,
  ipc_modsRequest,
  ipc_modsSaveInfo,
  ipc_modsSetCodes,
  ipc_modsSetController,
  ipc_modsSetRoomGame,
  ipc_modsUpdateBuild,
} from "./ipc";
import type { ModsService } from "./types";

const modsApi: ModsService = {
  async getState() {
    return ipc_modsGetState.renderer!.trigger({}).then(({ result }) => result);
  },
  async addBuild(input) {
    const { result } = await ipc_modsAddBuild.renderer!.trigger({ input });
    return result.build;
  },
  async updateBuild(id, input) {
    const { result } = await ipc_modsUpdateBuild.renderer!.trigger({ id, input });
    return result.build;
  },
  async removeBuild(id) {
    await ipc_modsRemoveBuild.renderer!.trigger({ id });
  },
  async inspectFolder(folder) {
    const { result } = await ipc_modsInspectFolder.renderer!.trigger({ folder });
    return result.parts;
  },
  async hashBuild(id) {
    const { result } = await ipc_modsHashBuild.renderer!.trigger({ id });
    return result.build;
  },
  async host(options) {
    await ipc_modsHost.renderer!.trigger(options);
  },
  async hostSet(options) {
    const { result } = await ipc_modsHostSet.renderer!.trigger(options);
    return result;
  },
  async checkGames(build) {
    await ipc_modsCheckGames.renderer!.trigger({ build });
  },
  async eventGame(id) {
    const { result } = await ipc_modsEventGame.renderer!.trigger({ id });
    return result;
  },
  async playOffline(buildId) {
    await ipc_modsPlayOffline.renderer!.trigger({ buildId });
  },
  async onlineBuildOf(id) {
    const { result } = await ipc_modsOnlineBuildOf.renderer!.trigger({ id });
    return result.build;
  },
  async playOnline(id) {
    const { result } = await ipc_modsPlayOnline.renderer!.trigger({ id });
    return result;
  },
  async playOnlineGame(gameId) {
    const { result } = await ipc_modsPlayOnlineGame.renderer!.trigger({ gameId });
    return result;
  },
  async hasOnlineGame(gameId) {
    const { result } = await ipc_modsHasOnlineGame.renderer!.trigger({ gameId });
    return result.has;
  },
  async join(options) {
    const { result } = await ipc_modsJoin.renderer!.trigger(options);
    return result;
  },
  async joinByCode(options) {
    const { result } = await ipc_modsJoinByCode.renderer!.trigger(options);
    return result;
  },
  async setRoomGame(roomHash, buildId) {
    await ipc_modsSetRoomGame.renderer!.trigger({ roomHash, buildId });
  },
  async checkRoomCards(options) {
    const { result } = await ipc_modsCheckRoomCards.renderer!.trigger(options);
    return result.checks;
  },
  async request(request) {
    await ipc_modsRequest.renderer!.trigger({ request });
  },
  async setController(controller) {
    await ipc_modsSetController.renderer!.trigger({ controller });
  },
  async refreshControllers() {
    await ipc_modsRefreshControllers.renderer!.trigger({});
  },
  async configureControllers() {
    await ipc_modsConfigureControllers.renderer!.trigger({});
  },
  async dismissError() {
    await ipc_modsDismissError.renderer!.trigger({});
  },
  async checkFiles(id) {
    const { result } = await ipc_modsCheckFiles.renderer!.trigger({ id });
    return result;
  },
  async cardCodesets(sdPath, discPath) {
    const { result } = await ipc_modsCardCodesets.renderer!.trigger({ sdPath, discPath });
    return result.sets;
  },
  async saveInfo(id) {
    const { result } = await ipc_modsSaveInfo.renderer!.trigger({ id });
    return result.save;
  },
  async importSave(id, source) {
    const { result } = await ipc_modsImportSave.renderer!.trigger({ id, source });
    return result;
  },
  async openSaveFolder(id) {
    await ipc_modsOpenSaveFolder.renderer!.trigger({ id });
  },
  async codeLists(id) {
    const { result } = await ipc_modsCodeLists.renderer!.trigger({ id });
    return result;
  },
  async setCodes(id, codes) {
    const { result } = await ipc_modsSetCodes.renderer!.trigger({ id, codes });
    return result.codes;
  },
  async databaseCodes(id) {
    const { result } = await ipc_modsDatabaseCodes.renderer!.trigger({ id });
    return result.codes;
  },
  onEvent(handle) {
    const { destroy } = ipc_modsEvent.renderer!.handle(async (event) => handle(event));
    return destroy;
  },
};

export default modsApi;
