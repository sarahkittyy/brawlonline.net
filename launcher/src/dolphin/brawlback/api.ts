/* eslint-disable import/no-default-export */
import {
  ipc_brawlbackCancelConnect,
  ipc_brawlbackCancelJob,
  ipc_brawlbackConnect,
  ipc_brawlbackDisconnect,
  ipc_brawlbackGetState,
  ipc_brawlbackJoinRoom,
  ipc_brawlbackLeaveRoom,
  ipc_brawlbackRemove,
  ipc_brawlbackSetUp,
  ipc_brawlbackState,
  ipc_brawlbackWatchRooms,
} from "./ipc";
import type { BrawlbackService } from "./types";

const brawlbackApi: BrawlbackService = {
  async getState() {
    const { result } = await ipc_brawlbackGetState.renderer!.trigger({});
    return result;
  },
  async connect(mode = "sign-in") {
    const { result } = await ipc_brawlbackConnect.renderer!.trigger({ mode });
    if (!result.ok) {
      const err = new Error(result.message);
      (err as Error & { cancelled?: boolean }).cancelled = result.cancelled;
      throw err;
    }
    return result.state;
  },
  async cancelConnect() {
    await ipc_brawlbackCancelConnect.renderer!.trigger({});
  },
  async disconnect() {
    await ipc_brawlbackDisconnect.renderer!.trigger({});
  },
  async setUp() {
    await ipc_brawlbackSetUp.renderer!.trigger({});
  },
  async cancelJob() {
    await ipc_brawlbackCancelJob.renderer!.trigger({});
  },
  async remove() {
    await ipc_brawlbackRemove.renderer!.trigger({});
  },
  async watchRooms(watching) {
    await ipc_brawlbackWatchRooms.renderer!.trigger({ watching });
  },
  async joinRoom(id, password = "") {
    const { result } = await ipc_brawlbackJoinRoom.renderer!.trigger({ id, password });
    if (!result.ok) {
      throw new Error(result.message);
    }
  },
  async leaveRoom() {
    await ipc_brawlbackLeaveRoom.renderer!.trigger({});
  },
  onState(handle) {
    const { destroy } = ipc_brawlbackState.renderer!.handle(async (state) => handle(state));
    return destroy;
  },
};

export default brawlbackApi;
