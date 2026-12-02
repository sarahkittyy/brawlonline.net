import { clsx } from "clsx";

import { BrawlbackMessages } from "@/pages/settings/addons_settings/brawlback.messages";

import styles from "./brawlback.module.css";

/**
 * "Emissary does not support Brawlback." / "Dolphin will be used." (Sarah's words, on two lines): shown, in full, only while Play
 * Project+ with says EmissaryRecomp and Unranked also searches Brawlback (docs/design/brawlback-crossplay.md): under
 * Home's Unranked row, on Brawlback's card and under EmissaryRecomp in Settings > Game. A match Brawlback made closes the player's
 * game and opens Brawlback's Dolphin, whichever engine theirs is. The sentence alone, in the warning's colour: no sign
 * before it, nothing behind a tooltip; a line for each of its two sentences, never broken elsewhere. Its size is its
 * place's (`className`).
 */
export const BrawlbackEmissaryNotice = ({ className }: { className?: string }) => (
  <div className={clsx(styles.notice, className)} role="note" data-testid="brawlback-emissary-notice">
    {BrawlbackMessages.emissaryNotUsed().map((line) => (
      <div key={line} className={styles.noticeLine}>
        {line}
      </div>
    ))}
  </div>
);
