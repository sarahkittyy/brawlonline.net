import { RankBadge } from "@/components/rank_badge/rank_badge";
import type { ProfileRanked } from "@/services/backend/types";

import { ProfileMessages as Messages } from "./profile.messages";
import styles from "./profile.module.css";

/** After the rank's name, the highest rank held when it is above it: "(Peak: [badge])" (docs/design/profiles.md §12). */
export const PeakRank = ({ ranked }: { ranked: ProfileRanked }) =>
  ranked.peakRank ? (
    <span className={styles.peak} data-testid="profile-peak">
      ({Messages.peak()}
      <span className={styles.peakBadge}>
        <RankBadge rank={ranked.peakRank} size="inline" />
      </span>
      )
    </span>
  ) : null;
