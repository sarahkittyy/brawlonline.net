import type { EmptyPayload, SuccessPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { WiiCardAbout, WiiCardAccount, WiiCardDrive, WiiCardMade } from "./types";

// ppo-wii-card setup.rs

export const ipc_wiiCardAbout = makeEndpoint.main("wiiCard_about", <{ account: WiiCardAccount }>_, <WiiCardAbout>_);

export const ipc_wiiCardDrives = makeEndpoint.main("wiiCard_drives", <EmptyPayload>_, <{ drives: WiiCardDrive[] }>_);

export const ipc_wiiCardFormat = makeEndpoint.main(
  "wiiCard_format",
  <{ folder: string }>_,
  <{ format: string | null }>_,
);

export const ipc_wiiCardMake = makeEndpoint.main(
  "wiiCard_make",
  <
    {
      online: boolean;
      lessLag: boolean;
      custom: boolean;
      profile?: string;
      folder: string;
      account: WiiCardAccount;
    }
  >_,
  <WiiCardMade>_,
);

export const ipc_wiiCardCancel = makeEndpoint.main("wiiCard_cancel", <EmptyPayload>_, <SuccessPayload>_);

export const ipc_wiiCardProgressEvent = makeEndpoint.renderer("wiiCard_progress", <{ progress: number }>_);
