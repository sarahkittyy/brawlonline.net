import CircularProgress from "@mui/material/CircularProgress";
import type { LibrarySkin, SkinPictures } from "@skins/types";
import { skinUsable } from "@skins/types";

import { Portrait } from "./portrait";

type Props = {
  skin: LibrarySkin;
  /** The game's own picture of it: undefined while it is being made, null when it can't be. */
  thumb: string | null | undefined;
  pictures?: SkinPictures;
  /** Of the fighter's icon, when there is nothing else to show. */
  size: number;
};

/** A skin as the game draws it, or what there is instead. */
export const SkinThumb = ({ skin, thumb, pictures, size }: Props) =>
  thumb ? (
    <img src={thumb} alt="" draggable={false} />
  ) : thumb === undefined && skinUsable(skin) ? (
    <CircularProgress size={20} />
  ) : (
    <Portrait kind={skin.kind} pictures={pictures} size={size} />
  );
