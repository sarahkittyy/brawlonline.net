import type { PlayKey } from "@dolphin/types";

/** The account logged in now. `user`: its play key, null while the account server has not answered. */
export type WiiCardAccount = { uid: string | null; user: PlayKey | null };

/** What a card for a real Wii would have (docs/wii.md). */
export type WiiCardAbout = {
  /** The connect code a card with Brawl Online is signed in as. */
  code: string | null;
};

/** A card (or USB drive) in this PC. */
export type WiiCardDrive = {
  /** Its root. */
  folder: string;
  /** As the PC's own file manager names it: "SDHC (E:)", "SDHC". */
  name: string;
  /** How much fits on it. */
  bytes: number;
  /** How it is formatted, when a Wii can't read that. */
  wrongFormat: string | null;
};

export type WiiCardMade = {
  /** The card's files. */
  folder: string;
  /** How many skins are on it. */
  skins: number;
  /** The names of the skins that are on here and found no costume to replace there, or are too large. */
  leftOut: string[];
  signedIn: boolean;
  /** The card had no room for Project+'s full release and has its Wii Lite. */
  lite: boolean;
  /** At the root of a card. Else `folder` is somewhere else, to be copied to one. */
  onCard: boolean;
};

export type WiiCardApi = {
  about(account: WiiCardAccount): Promise<WiiCardAbout>;
  /** The cards in this PC now. */
  drives(): Promise<WiiCardDrive[]>;
  /** How the card at `folder` is formatted, when a Wii can't read that; null: it can, or nobody knows. */
  format(folder: string): Promise<string | null>;
  /** (`custom`: with the player's skins, stages and music, as they are in `profile`, else as they are now.) Makes the card in `folder`: on it, if that is an SD card, else in a folder of its own there. */
  make(options: {
    online: boolean;
    lessLag: boolean;
    custom: boolean;
    profile?: string;
    folder: string;
    account: WiiCardAccount;
  }): Promise<WiiCardMade>;
  cancel(): Promise<void>;
  /** How much of the card is done, 0 to 1. */
  onProgress(handle: (progress: number) => void): () => void;
};
