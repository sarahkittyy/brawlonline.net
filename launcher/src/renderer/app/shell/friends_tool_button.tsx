import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import Badge from "@mui/material/Badge";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";

import { useGlobalUnread } from "@/lib/social/global_chat_seen";
import { useFriendsModal } from "@/lib/social/use_friends_modal";
import { useSocial } from "@/lib/social/use_social";

/** Clean circular icon button that slides out the Friends & Global Chat right sidebar. */
export const FriendsToolButton = ({
  placement,
  shortcutLabel = "Y/-",
}: {
  placement?: "right" | "top";
  shortcutLabel?: string;
}) => {
  const openModal = useFriendsModal((s) => s.openModal);
  const incoming = useSocial((s) => s.state.friends.incoming.filter((p) => !s.state.ignored.includes(p.uid)).length);
  const unreadChat = useGlobalUnread();
  const count = incoming + unreadChat;

  return (
    <Tooltip title={`Friends & Chat (${shortcutLabel})`} placement={placement}>
      <IconButton
        aria-label={`Friends & Chat (${shortcutLabel})`}
        onClick={() => openModal("friends")}
        data-testid="pill-friends-button"
      >
        <Badge badgeContent={count > 0 ? count : undefined} color="warning">
          <PeopleAltOutlinedIcon />
        </Badge>
      </IconButton>
    </Tooltip>
  );
};
