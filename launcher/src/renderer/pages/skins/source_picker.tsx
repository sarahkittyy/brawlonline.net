import { PRODUCT_NAME } from "@common/product";
import Tooltip from "@mui/material/Tooltip";
import type { ListingSource } from "@skins/types";
import { clsx } from "clsx";

import ours from "@/app/shell/images/logo.png";

import gamebanana from "./images/gamebanana.png";
import nucleus from "./images/nucleus.png";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** The sites Install's mods are from, each by its own icon. */
export const SOURCES: { id: ListingSource; name: string; icon: string }[] = [
  { id: "brawlonline", name: PRODUCT_NAME, icon: ours },
  { id: "gamebanana", name: "GameBanana", icon: gamebanana },
  { id: "nucleus", name: "SSBM Nucleus", icon: nucleus },
];

type Props = {
  /** The sites that are on; none: every site's mods are listed. */
  value: ListingSource[];
  onChange: (sources: ListingSource[]) => void;
};

/** Whose mods Install lists: each site is on or off by itself, All turns them all off. */
export const SourcePicker = ({ value, onChange }: Props) => (
  <div className={clsx(styles.seg, styles.sites)} role="group">
    <button type="button" aria-pressed={value.length === 0} onClick={() => onChange([])} data-testid="skins-source-all">
      {Messages.all()}
    </button>
    {SOURCES.map(({ id, name, icon }) => (
      <Tooltip key={id} title={name}>
        <button
          type="button"
          className={styles.site}
          aria-label={name}
          aria-pressed={value.includes(id)}
          onClick={() => onChange(value.includes(id) ? value.filter((s) => s !== id) : [...value, id])}
          data-testid={`skins-source-${id}`}
        >
          <img src={icon} alt="" />
        </button>
      </Tooltip>
    ))}
  </div>
);
