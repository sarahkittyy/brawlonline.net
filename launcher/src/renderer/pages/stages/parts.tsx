import BlockIcon from "@mui/icons-material/Block";
import LandscapeIcon from "@mui/icons-material/Landscape";
import Tooltip from "@mui/material/Tooltip";
import type { StageSkin } from "@stages/types";
import { stageOnline, stageUsable } from "@stages/types";

import { OfflineMark } from "../skins/marks";
import pageStyles from "../skins/skins_page.module.css";
import type { Where } from "./places";
import { buttonOf, stagePicture } from "./places";
import { StagesMessages as Messages } from "./stages_page.messages";
import styles from "./stages_page.module.css";
import { useStages } from "./stages_store";

/** Where a stage goes: the stage, the button held for the layout, and the layout's name. */
export const WhereName = ({ where }: { where: Where }) => {
  const button = buttonOf(where.layout);
  return (
    <span className={styles.where}>
      {where.place.name}
      {button && <kbd>{button}</kbd>}
      {where.layout.name && <em>{where.layout.name}</em>}
    </span>
  );
};

/** A stage's picture: its mod's, else one of its icons, else the stage select's of where it goes. */
export const StagePicture = ({ skin, stock }: { skin: StageSkin; stock?: string }) => {
  const icons = useStages((s) => s.icons);
  const picture = stagePicture(skin, icons) ?? stock;
  return (
    <span className={styles.picture} style={{ backgroundImage: picture }}>
      {!picture && <LandscapeIcon />}
    </span>
  );
};

/** What our checks say against a stage; nothing for one that plays online. */
export const StageMark = ({ skin }: { skin: StageSkin }) =>
  !stageUsable(skin) ? (
    <Tooltip title={Messages.noStage()}>
      <span className={styles.bad} role="img" aria-label={Messages.noStage()}>
        <BlockIcon data-testid="stage-unusable" />
      </span>
    </Tooltip>
  ) : (
    !stageOnline(skin) && (
      <span className={pageStyles.mark}>
        <OfflineMark testId="stage-offline-only" />
      </span>
    )
  );
