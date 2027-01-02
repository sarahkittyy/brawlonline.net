import { PRODUCT_NAME } from "@common/product";
import Tooltip from "@mui/material/Tooltip";
import type { ListingSource } from "@skins/types";
import { clsx } from "clsx";

import ours from "@/app/shell/images/logo.png";

import gamebanana from "./images/gamebanana.png";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** The sites Install's mods are from, each by its own icon. */
const SOURCES: { id: ListingSource; name: string; icon: string }[] = [
  { id: "brawlonline", name: PRODUCT_NAME, icon: ours },
  { id: "gamebanana", name: "GameBanana", icon: gamebanana },
];

type Props = {
  /** null: every site's. */
  value: ListingSource | null;
  onChange: (source: ListingSource | null) => void;
};

/** Whose mods Install lists: every site's, or one's. */
export const SourcePicker = ({ value, onChange }: Props) => (
  <div className={clsx(styles.seg, styles.sites)} role="group">
    <button type="button" aria-pressed={value === null} onClick={() => onChange(null)} data-testid="skins-source-all">
      {Messages.all()}
    </button>
    {SOURCES.map(({ id, name, icon }) => (
      <Tooltip key={id} title={name}>
        <button
          type="button"
          className={styles.site}
          aria-label={name}
          aria-pressed={value === id}
          onClick={() => onChange(id)}
          data-testid={`skins-source-${id}`}
        >
          <img src={icon} alt="" />
        </button>
      </Tooltip>
    ))}
  </div>
);
