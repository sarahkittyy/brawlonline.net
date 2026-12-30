import DownloadIcon from "@mui/icons-material/Download";
import LandscapeIcon from "@mui/icons-material/Landscape";
import SearchOffIcon from "@mui/icons-material/SearchOff";
import Button from "@mui/material/Button";
import type { MusicArt } from "@music/types";
import type { StageLibrary } from "@stages/types";
import { layoutsFor, stageUsable } from "@stages/types";

import { SkinSwitch } from "../skins/skin_switch";
import pageStyles from "../skins/skins_page.module.css";
import { StageMark, StagePicture, WhereName } from "./parts";
import type { StagePlace } from "./places";
import { onOf, placePicture, whereIs } from "./places";
import { StageIcon } from "./stage_icon";
import { StagesMessages as Messages } from "./stages_page.messages";
import styles from "./stages_page.module.css";
import { turnStage, useStages } from "./stages_store";

type Props = { library: StageLibrary; art: MusicArt | null; places: StagePlace[]; search: string; game: string };

/** The player's stages, each with the first stage it is on, or would go on. */
export const DownloadedStages = ({ library, art, places, search, game }: Props) => {
  const words = search.trim().toLowerCase();
  const all = library.skins.map((skin) => {
    const on = onOf(library, skin.sha256);
    const where = whereIs(places, on[0] ?? layoutsFor(skin)[0]);
    return { skin, on, where };
  });
  const shown = all
    .filter(
      ({ skin, where }) => !words || [skin.name, where?.place.name ?? ""].some((n) => n.toLowerCase().includes(words)),
    )
    .sort((a, b) => b.skin.addedAt - a.skin.addedAt);
  if (shown.length === 0) {
    return (
      <div className={styles.none}>
        <div className={pageStyles.empty} data-testid="stages-empty">
          {all.length > 0 ? <SearchOffIcon /> : <LandscapeIcon />}
          {all.length === 0 && (
            <Button
              variant="contained"
              startIcon={<DownloadIcon />}
              onClick={() => useStages.setState({ view: "install" })}
            >
              {Messages.install()}
            </Button>
          )}
        </div>
      </div>
    );
  }
  return (
    <div className={styles.cards}>
      {shown.map(({ skin, on, where }) => (
        <div key={skin.sha256} className={pageStyles.card} data-testid="own-stage">
          <button
            type="button"
            className={pageStyles.open}
            aria-label={skin.name}
            onClick={() => useStages.setState({ detail: { sha256: skin.sha256 } })}
          >
            <StagePicture skin={skin} stock={where ? placePicture(art, where.place, where.layout) : undefined} />
          </button>
          {where && <StageIcon where={where} skin={skin} game={game} corner={true} />}
          <div className={pageStyles.cardText}>
            <span className={pageStyles.cardTitle}>
              <span className={pageStyles.cardName} title={skin.name}>
                {skin.name}
              </span>
              <StageMark skin={skin} />
            </span>
            <span className={styles.cardFoot}>
              {where ? <WhereName where={where} /> : <span />}
              {on.length > 1 && <em>+{on.length - 1}</em>}
              {stageUsable(skin) && (
                <span className={pageStyles.cardAction}>
                  <SkinSwitch name={skin.name} on={on.length > 0} onToggle={(to) => turnStage(skin.sha256, to)} />
                </span>
              )}
            </span>
          </div>
        </div>
      ))}
    </div>
  );
};
