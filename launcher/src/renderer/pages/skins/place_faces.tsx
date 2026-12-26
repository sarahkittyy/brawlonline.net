import GroupsIcon from "@mui/icons-material/Groups";
import PersonIcon from "@mui/icons-material/Person";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin, SkinPictures } from "@skins/types";

import type { PlaceSide } from "./costume_picker";
import { FighterIcon } from "./fighter";
import styles from "./place_faces.module.css";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import { othersSee, usePplusSlots } from "./use_pplus_slots";

type Props = {
  skin: LibrarySkin;
  thumb: string | null | undefined;
  pictures?: SkinPictures;
  onClick: (side: PlaceSide) => void;
};

/** What the player sees of a skin in Project+ and what the others do: each opens its side of costume_picker.tsx. */
export const PlaceFaces = ({ skin, thumb, pictures, onClick }: Props) => {
  const slots = usePplusSlots(skin.sha256);
  const face = (side: PlaceSide, label: string, icon: React.ReactElement, url: string | null | undefined) => (
    <Tooltip title={label}>
      <button type="button" aria-label={label} onClick={() => onClick(side)} data-testid={`skin-place-${side}`}>
        {icon}
        {url ? (
          <img src={url} alt="" draggable={false} />
        ) : (
          <span>{(slots || side === "you") && <FighterIcon kind={skin.kind} size={24} />}</span>
        )}
      </button>
    </Tooltip>
  );
  return (
    <span className={styles.faces}>
      {face("you", Messages.youSee(), <PersonIcon />, pictures?.csp?.own ? pictures.csp.url : thumb)}
      {face("others", Messages.othersSee(), <GroupsIcon />, othersSee(skin, slots ?? []).portrait)}
    </span>
  );
};
