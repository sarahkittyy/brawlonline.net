import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import Badge from "@mui/material/Badge";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";

import { useFriendsModal } from "@/lib/social/use_friends_modal";
import { useSocial } from "@/lib/social/use_social";

import styles from "./sidebar.module.css";

/** Pill quick-action button opening the Friends & Online Players overlay directly to the Friends list. */
export const FriendsToolButton = ({
  placement,
  compactChip = false,
  shortcutLabel = "Y",
}: {
  placement?: "right" | "top";
  compactChip?: boolean;
  shortcutLabel?: string;
}) => {
  const openModal = useFriendsModal((s) => s.openModal);
  const incoming = useSocial((s) => s.state.friends.incoming.filter((p) => !s.state.ignored.includes(p.uid)).length);

  if (compactChip) {
    return (
      <Tooltip title={`Friends & Online Players (${shortcutLabel})`} placement={placement}>
        <button
          type="button"
          className={styles.pillActionChip}
          aria-label={`Friends (${shortcutLabel})`}
          onClick={() => openModal("friends")}
          data-testid="pill-friends-button"
        >
          <Badge badgeContent={incoming > 0 ? incoming : undefined} color="warning">
            <PeopleAltOutlinedIcon fontSize="small" />
          </Badge>
          <span className={styles.pillActionText}>Friends</span>
          <kbd className={styles.pillKeycap}>{shortcutLabel}</kbd>
        </button>
      </Tooltip>
    );
  }

  return (
    <Tooltip title={`Friends (${shortcutLabel})`} placement={placement}>
      <IconButton aria-label="Friends" onClick={() => openModal("friends")} data-testid="pill-friends-button">
        <Badge badgeContent={incoming > 0 ? incoming : undefined} color="warning">
          <PeopleAltOutlinedIcon />
        </Badge>
      </IconButton>
    </Tooltip>
  );
};
