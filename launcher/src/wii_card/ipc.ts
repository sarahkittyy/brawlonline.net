import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { WiiCardAbout, WiiCardMade } from "./types";

// ppo-wii-card setup.rs

export const ipc_wiiCardAbout = makeEndpoint.main("wiiCard_about", <EmptyPayload>_, <WiiCardAbout>_);

export const ipc_wiiCardFormat = makeEndpoint.main(
  "wiiCard_format",
  <{ folder: string }>_,
  <{ format: string | null }>_,
);

export const ipc_wiiCardMake = makeEndpoint.main(
  "wiiCard_make",
  <{ online: boolean; lessLag: boolean; custom: boolean; profile?: string; folder: string }>_,
  <WiiCardMade>_,
);

export const ipc_wiiCardCancel = makeEndpoint.main("wiiCard_cancel", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_wiiCardProgressEvent = makeEndpoint.renderer("wiiCard_progress", <{ progress: number }>_);
