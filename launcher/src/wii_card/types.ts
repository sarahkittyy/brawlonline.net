/** What a card for a real Wii can have (docs/wii.md). */
export type WiiCardAbout = {
  /** Brawl Online's release for the Wii; null: none yet, or no answer. */
  version: string | null;
  /** The connect code a card with Brawl Online is signed in as. */
  code: string | null;
};

export type WiiCardMade = {
  /** The card's files. */
  folder: string;
  /** How many skins are on it. */
  skins: number;
  /** The names of the skins that are on here and found no costume to replace there, or are too large. */
  leftOut: string[];
  signedIn: boolean;
};

export type WiiCardApi = {
  about(): Promise<WiiCardAbout>;
  /** How the card at `folder` is formatted, when a Wii can't read that; null: it can, or nobody knows. */
  format(folder: string): Promise<string | null>;
  /** (`custom`: with the player's skins, stages and music.) Makes the card in `folder`: on it, if that is an SD card, else in a folder of its own there. */
  make(options: { online: boolean; lessLag: boolean; custom: boolean; folder: string }): Promise<WiiCardMade>;
  cancel(): Promise<void>;
  /** How much of the card is done, 0 to 1. */
  onProgress(handle: (progress: number) => void): () => void;
};
