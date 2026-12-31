import CheckroomIcon from "@mui/icons-material/Checkroom";
import LandscapeIcon from "@mui/icons-material/Landscape";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import TextureIcon from "@mui/icons-material/Texture";
import type { ProfileOn, ProfilePart, ProfileParts } from "@profiles/types";

import { TickBox } from "@/components/tick_box/tick_box";

import { ProfilesMessages as Messages } from "./profiles.messages";
import styles from "./profiles.module.css";

/** The page's tabs, as a profile has them. */
export const PARTS: { part: ProfilePart; on: keyof ProfileOn; label: () => string; Icon: typeof CheckroomIcon }[] = [
  { part: "skins", on: "skins", label: Messages.skins, Icon: CheckroomIcon },
  { part: "textures", on: "textures", label: Messages.textures, Icon: TextureIcon },
  { part: "stages", on: "stages", label: Messages.stages, Icon: LandscapeIcon },
  { part: "music", on: "songs", label: Messages.music, Icon: MusicNoteIcon },
];

export const ALL_PARTS: ProfileParts = { skins: true, textures: true, stages: true, music: true };

/** How much of each is on; what has nothing on isn't named. */
export const PartCounts = ({ on }: { on: ProfileOn }) => {
  const some = PARTS.filter((p) => on[p.on].length > 0);
  return (
    <span className={styles.counts}>
      {some.length === 0 && Messages.nothingOn()}
      {some.map(({ part, on: of, label, Icon }) => (
        <span key={part} title={label()} aria-label={`${label()}: ${on[of].length}`}>
          <Icon />
          {on[of].length}
        </span>
      ))}
    </span>
  );
};

type RowsProps = {
  parts: ProfileParts;
  /** Of each part: how many there are, and what is said of them. */
  of: Record<ProfilePart, { count: number; note?: string }>;
  disabled?: boolean;
  onChange: (parts: ProfileParts) => void;
};

/** The parts to tick, of those there is something of. */
export const PartRows = ({ parts, of, disabled, onChange }: RowsProps) => (
  <div className={styles.parts}>
    {PARTS.filter(({ part }) => of[part].count > 0).map(({ part, label, Icon }) => (
      <button
        key={part}
        type="button"
        role="checkbox"
        aria-checked={parts[part]}
        aria-label={label()}
        disabled={disabled}
        className={styles.part}
        onClick={() => onChange({ ...parts, [part]: !parts[part] })}
        data-testid={`profile-part-${part}`}
      >
        <TickBox ticked={parts[part]} />
        <Icon className={styles.partIcon} />
        <span className={styles.partName}>{label()}</span>
        {of[part].note && <span className={styles.partNote}>{of[part].note}</span>}
        <span className={styles.partCount}>{of[part].count}</span>
      </button>
    ))}
  </div>
);
