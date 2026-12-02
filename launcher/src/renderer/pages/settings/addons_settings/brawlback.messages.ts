// Settings > Add-ons' Brawlback card (brawlback_setting_view.tsx). Its other words are the launcher's own:
// EmissaryRecomp's card (addons_settings.messages.ts), Twitch's Connect account / Disconnect, the online list's
// "N online", Other Games' "SD card" / "Disc image". New words here are for Sarah's review.
export const BrawlbackMessages = {
  // A proper name: the set-up's first step (Brawlback's own Dolphin).
  dolphin: () => "Dolphin",
  // What connecting an account does, under the card's name while no account is connected; the switch's label after.
  crossplay: () => "Unranked also searches Brawlback",
  // The Settings disc's MD5 is not one of the discs Brawlback's Project+ config lists (the MD5 shows under it).
  discUnlisted: () => "Your disc image is not one Brawlback's players use.",
};
