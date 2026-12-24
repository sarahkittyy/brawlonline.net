import PersonIcon from "@mui/icons-material/Person";
import type { MusicArt } from "@music/types";
import type { StageLibrary } from "@stages/types";
import { useMemo } from "react";

import musicStyles from "../music/music_page.module.css";
import type { StagePlace } from "./places";
import { placePicture } from "./places";
import styles from "./stages_page.module.css";
import { useStages } from "./stages_store";

type Props = { library: StageLibrary; art: MusicArt | null; places: StagePlace[]; search: string };

/** Every stage of the stage select; one that shows a stage of the player's has its picture. */
export const StagesGrid = ({ library, art, places, search }: Props) => {
  const by = useMemo(() => new Map(library.skins.map((s) => [s.sha256, s])), [library]);
  const words = search.trim().toLowerCase();
  const mine = (p: StagePlace) => p.layouts.flatMap((l) => by.get(library.on[l.id]) ?? []);
  // (The player's stage, or a layout, finds the stage it is on.)
  const shown = places.filter(
    (p) =>
      !words ||
      [p.name, ...p.layouts.map((l) => l.name), ...mine(p).map((s) => s.name)].some((n) =>
        n.toLowerCase().includes(words),
      ),
  );
  return (
    <div className={musicStyles.grid} data-testid="stages-grid">
      {shown.map((p) => {
        const on = mine(p);
        const first = by.get(library.on[p.layouts[0].id]);
        const picture = first?.picture ? `url("${first.picture}")` : placePicture(art, p);
        return (
          <button
            key={p.id}
            type="button"
            className={styles.stage}
            onClick={() => useStages.setState({ stage: p.id, layout: null })}
            data-testid={`stage-${p.id}`}
          >
            <span className={musicStyles.picture} style={{ backgroundImage: picture }} />
            <span className={musicStyles.cardName}>
              <span>{p.name}</span>
              {on.length > 0 && (
                <em className={musicStyles.mineText}>
                  <PersonIcon fontSize="inherit" />
                  {on.length}
                </em>
              )}
            </span>
          </button>
        );
      })}
    </div>
  );
};
