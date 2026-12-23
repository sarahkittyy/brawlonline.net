import CheckIcon from "@mui/icons-material/Check";
import QueueMusicIcon from "@mui/icons-material/QueueMusic";
import Checkbox from "@mui/material/Checkbox";
import Tooltip from "@mui/material/Tooltip";
import type { MusicArt } from "@music/types";

import { MusicMessages as Messages } from "./music_page.messages";
import styles from "./music_page.module.css";
import type { Place } from "./stages";
import { listsOf, MENU, pictureOf } from "./stages";

type Props = {
  art: MusicArt | null;
  places: Place[];
  /** The ids of the places that have it. */
  on: ReadonlySet<string>;
  /** Those that have it for a playlist. */
  byPlaylist?: ReadonlySet<string>;
  onSet: (lists: string[], on: boolean) => void;
};

/** The stages a song or a playlist is on: a click puts it on one, with all its layouts, or takes it off. */
export const StagePicker = ({ art, places, on, byPlaylist, onSet }: Props) => {
  const stages = places.filter((p) => p.id !== MENU);
  const every = stages.length > 0 && stages.every((p) => on.has(p.id));
  return (
    <>
      <div className={styles.label}>
        {Messages.stages()}
        <label className={styles.allStages}>
          <Checkbox
            size="small"
            checked={every}
            indeterminate={!every && stages.some((p) => on.has(p.id))}
            onChange={() => onSet(listsOf(stages), !every)}
          />
          {Messages.all()}
        </label>
      </div>
      <div className={styles.pickStages}>
        {places.map((p) => (
          <Tooltip key={p.id} title={p.name}>
            <button
              type="button"
              aria-label={p.name}
              aria-pressed={on.has(p.id)}
              style={{ backgroundImage: pictureOf(art, p) }}
              onClick={() => onSet(listsOf([p]), !on.has(p.id))}
            >
              {(!art || p.icon === null) && p.name}
              {on.has(p.id) ? (
                <CheckIcon />
              ) : (
                byPlaylist?.has(p.id) && (
                  <u>
                    <QueueMusicIcon />
                  </u>
                )
              )}
            </button>
          </Tooltip>
        ))}
      </div>
    </>
  );
};

const MOST_PICTURES = 2;

/** The first pictures of the places something is on, and how many more there are. */
export const PlacePictures = ({ art, at }: { art: MusicArt | null; at: Place[] }) => (
  <Tooltip title={at.map((p) => p.name).join(", ")}>
    <div className={styles.at}>
      {at.slice(0, MOST_PICTURES).map((p) => (
        <i key={p.id} style={{ backgroundImage: pictureOf(art, p) }} />
      ))}
      {at.length > MOST_PICTURES && <b>+{at.length - MOST_PICTURES}</b>}
    </div>
  </Tooltip>
);
