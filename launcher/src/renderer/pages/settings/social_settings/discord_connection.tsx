import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";

import { TwitchMessages } from "@/components/twitch/twitch.messages";
import { useDiscordLink, useDiscordLinkActions } from "@/lib/discord/use_discord_link";

import styles from "./discord_connection.module.css";

/**
 * The player's own Discord connection (docs/design/coins-backend.md), for Settings > Social: Connect account, or the
 * connected Discord username and Disconnect, as Twitch's row (components/twitch/twitch.tsx TwitchConnection) and with
 * its words. Nothing while the server can't connect Discord accounts.
 */
export const DiscordConnection = () => {
  const link = useDiscordLink();
  const { connect, disconnect, waiting } = useDiscordLinkActions();
  if (!link?.available) {
    return null;
  }
  if (!link.linked) {
    return (
      <Button
        size="small"
        variant="outlined"
        color="secondary"
        className={styles.connect}
        onClick={() => void connect()}
        disabled={waiting}
        startIcon={waiting ? <CircularProgress size={12} color="inherit" /> : undefined}
        data-testid="discord-connect"
      >
        {TwitchMessages.connectAccount()}
      </Button>
    );
  }
  return (
    <span className={styles.connected} data-testid="discord-connected">
      <span className={styles.name}>{link.linked.username}</span>
      <Button variant="outlined" color="secondary" size="small" onClick={() => void disconnect()}>
        {TwitchMessages.disconnect()}
      </Button>
    </span>
  );
};
