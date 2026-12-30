import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import DownloadIcon from "@mui/icons-material/Download";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Radio from "@mui/material/Radio";
import type { MusicArt } from "@music/types";
import type { StageLibrary } from "@stages/types";
import { clsx } from "clsx";

import musicStyles from "../music/music_page.module.css";
import { StageMark, StagePicture } from "./parts";
import type { StagePlace } from "./places";
import { buttonOf, placePicture, skinsFor, stagePicture } from "./places";
import { StageIcon } from "./stage_icon";
import { StagesMessages as Messages } from "./stages_page.messages";
import styles from "./stages_page.module.css";
import { turnStage, useStages } from "./stages_store";

const set = useStages.setState;

/** One stage: its layouts, and which of the player's stages that fit it each shows. */
export const StageView = ({
  library,
  art,
  place,
  game,
}: {
  library: StageLibrary;
  art: MusicArt | null;
  place: StagePlace;
  /** What its own stage is called by. */
  game: string;
}) => {
  const picked = useStages((s) => s.layout);
  const icons = useStages((s) => s.icons);
  const layout = place.layouts.find((l) => l.id === picked) ?? place.layouts[0];
  const skins = skinsFor(library, layout.id);
  const on = library.on[layout.id];
  const shown = skins.find((s) => s.sha256 === on);
  const stock = placePicture(art, place, layout);
  return (
    <div data-testid="stage-view">
      <div className={musicStyles.hero} style={{ backgroundImage: (shown && stagePicture(shown, icons)) ?? stock }}>
        <IconButton
          size="small"
          className={musicStyles.back}
          aria-label={Messages.back()}
          onClick={() => set({ stage: null })}
        >
          <ArrowBackIcon />
        </IconButton>
        <span className={musicStyles.placeName}>{place.name}</span>
        {place.layouts.length > 1 && (
          <div className={musicStyles.layouts} role="tablist">
            {place.layouts.map((l) => {
              const button = buttonOf(l);
              return (
                <button
                  key={l.id}
                  type="button"
                  role="tab"
                  aria-selected={l === layout}
                  className={clsx(styles.layout, library.on[l.id] && styles.mine)}
                  onClick={() => set({ layout: l.id })}
                >
                  <u style={{ backgroundImage: placePicture(art, place, l) }} />
                  {button && <kbd>{button}</kbd>}
                  {l.name || place.name}
                </button>
              );
            })}
          </div>
        )}
      </div>
      <div className={styles.rows} role="radiogroup" aria-label={layout.name || place.name}>
        <label className={styles.row}>
          <Radio
            size="small"
            checked={!shown}
            onChange={() => on && void turnStage(on, false, layout.id)}
            inputProps={{ "aria-label": game }}
          />
          <span className={styles.picture} style={{ backgroundImage: stock }} />
          <span className={styles.text}>
            <b>{layout.name || place.name}</b>
            <span>{game}</span>
          </span>
          {!shown && <StageIcon where={{ place, layout }} game={game} />}
        </label>
        {skins.map((s) => (
          <div key={s.sha256} className={clsx(styles.row, s === shown && styles.rowOn)} data-testid="stage-skin">
            <Radio
              size="small"
              checked={s === shown}
              onChange={() => void turnStage(s.sha256, true, layout.id)}
              inputProps={{ "aria-label": s.name }}
            />
            <button type="button" className={styles.openRow} onClick={() => set({ detail: { sha256: s.sha256 } })}>
              <StagePicture skin={s} stock={stock} />
              <span className={styles.text}>
                <b>{s.name}</b>
                <span>{s.author}</span>
              </span>
            </button>
            <StageMark skin={s} />
            <StageIcon where={{ place, layout }} skin={s} game={game} />
          </div>
        ))}
      </div>
      <Button
        variant="outlined"
        startIcon={<DownloadIcon />}
        onClick={() => set((was) => ({ view: "install", stage: null, list: { ...was.list, search: place.name } }))}
      >
        {Messages.install()}
      </Button>
    </div>
  );
};
