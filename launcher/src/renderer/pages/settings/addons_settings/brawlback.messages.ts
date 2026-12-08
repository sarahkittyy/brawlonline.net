// Settings > Add-ons' Brawlback card (brawlback_setting_view.tsx). Its other words are the launcher's own:
// EmissaryRecomp's card (addons_settings.messages.ts), Twitch's Connect account / Disconnect, the online list's
// "N online", Other Games' "SD card" / "Disc image". New words here are for Sarah's review.
export const BrawlbackMessages = {
  // A proper name: Brawlback's own Dolphin, before what its download does ("Dolphin · Downloading 41 MB / 96 MB").
  dolphin: () => "Dolphin",
  // What connecting an account does, under the card's name while no account is connected; the switch's label after.
  crossplay: () => "Unranked also searches Brawlback",
  // The card's last switch, in every state: Home shows nothing of Brawlback (Sarah's words, 2026-12-02).
  hideOnHome: () => "Hide Brawlback on homepage",
  // The match settings of Brawlback's own client, at the card's right under Disconnect (Sarah's words, 2026-12-04:
  // "the delay, buffer frames, and max ping"). Their choices reuse Settings > Game's "Automatic" / "N frames".
  delay: () => "Delay",
  buffer: () => "Buffer frames",
  maxPing: () => "Max ping",
  // The Settings disc's MD5 is not one of the discs Brawlback's Project+ config lists (the MD5 shows under it).
  discUnlisted: () => "Your disc image is not one Brawlback's players use.",
  // A newer Brawlback release is being installed over the one here (by itself: before every search, at the launcher's
  // start, every few hours): the card's and Other Games' progress line, and under Home's Unranked button. Nothing else
  // is said of an update (Sarah's board, 2026-12-01: "show very few words of just "Updating Brawlback"").
  updating: () => "Updating Brawlback",
  // While Play Project+ with says EmissaryRecomp and Unranked also searches Brawlback: under this card's switch, under
  // Home's Unranked button and under EmissaryRecomp in Settings > Game's picker (Sarah's words, 2026-12-01).
  // Two lines, a sentence each, wherever it shows (Sarah's board, 2026-12-01: "this should be two lines").
  emissaryNotUsed: (): [string, string] => ["Emissary does not support Brawlback.", "Dolphin will be used."],
};
