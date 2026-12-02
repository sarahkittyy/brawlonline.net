// Settings > Add-ons' Brawlback card (brawlback_setting_view.tsx). Its other words are the launcher's own:
// EmissaryRecomp's card (addons_settings.messages.ts), Twitch's Connect account / Disconnect, the online list's
// "N online", Other Games' "SD card" / "Disc image". New words here are for Sarah's review.
export const BrawlbackMessages = {
  // A proper name: Brawlback's own Dolphin, before what its download does ("Dolphin · Downloading 41 MB / 96 MB").
  dolphin: () => "Dolphin",
  // What connecting an account does, under the card's name while no account is connected; the switch's label after.
  crossplay: () => "Unranked also searches Brawlback",
  // The Settings disc's MD5 is not one of the discs Brawlback's Project+ config lists (the MD5 shows under it).
  discUnlisted: () => "Your disc image is not one Brawlback's players use.",
  // Brawlback's latest Dolphin refuses this launcher's tickets (status "outdated"): on this card and in Other Games'
  // Brawlback section; that Dolphin's own words show under it.
  outdated: () => "Brawlback changed. Update the launcher to play with it again.",
  // While Play Project+ with says EmissaryRecomp and Unranked also searches Brawlback: under this card's switch, under
  // Home's queue choice (while it says Brawl Online + Brawlback) and under EmissaryRecomp in Settings > Game's picker.
  emissaryNotUsed: () => "Brawlback matches are played in Brawlback's Dolphin, not EmissaryRecomp.",
};
