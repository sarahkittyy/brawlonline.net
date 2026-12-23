import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import type { BrawlBuild } from "@skins/types";

import { RankedGameArt } from "@/components/profile/ranked_games";

import { PPLUS } from "./builds";
import styles from "./skins_page.module.css";

type Props = {
  value: string;
  /** The other Brawl builds installed, after Project+. */
  builds: BrawlBuild[];
  onChange: (build: string) => void;
  testId: string;
};

/** The game a tab's switches are for, each with its picture as Home's chips have it. */
export const BuildSelect = ({ value, builds, onChange, testId }: Props) => (
  <Select
    size="small"
    className={styles.buildSelect}
    value={value}
    onChange={(e) => onChange(e.target.value)}
    inputProps={{ "data-testid": testId }}
  >
    {[PPLUS, ...builds].map((b) => (
      <MenuItem key={b.id} value={b.id}>
        <span className={styles.buildOption}>
          <RankedGameArt game={{ name: b.name, catalogId: b.id === PPLUS.id ? undefined : b.id }} size={22} />
          <span className={styles.buildName}>{b.name}</span>
        </span>
      </MenuItem>
    ))}
  </Select>
);
