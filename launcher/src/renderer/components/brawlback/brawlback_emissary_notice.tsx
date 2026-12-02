import { clsx } from "clsx";

import { BrawlbackMessages } from "@/pages/settings/addons_settings/brawlback.messages";

import styles from "./brawlback.module.css";

/**
 * "Brawlback matches are played in Brawlback's Dolphin, not EmissaryRecomp.": shown, in full, wherever Play Project+
 * with says EmissaryRecomp and Unranked also searches Brawlback (docs/design/brawlback-crossplay.md): Home's queue
 * choice, Brawlback's card and EmissaryRecomp's option in Settings > Game. A match Brawlback made closes the player's
 * game and opens Brawlback's Dolphin, whichever engine theirs is. The sentence alone, in the warning's colour: no sign
 * before it, nothing behind a tooltip. Its size is its place's (`className`).
 */
export const BrawlbackEmissaryNotice = ({ className }: { className?: string }) => (
  <div className={clsx(styles.notice, className)} role="note" data-testid="brawlback-emissary-notice">
    {BrawlbackMessages.emissaryNotUsed()}
  </div>
);
