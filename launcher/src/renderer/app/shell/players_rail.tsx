import ChatBubbleOutlineRoundedIcon from "@mui/icons-material/ChatBubbleOutlineRounded";
import KeyboardDoubleArrowLeftRoundedIcon from "@mui/icons-material/KeyboardDoubleArrowLeftRounded";
import KeyboardDoubleArrowRightRoundedIcon from "@mui/icons-material/KeyboardDoubleArrowRightRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import useMediaQuery from "@mui/material/useMediaQuery";
import type { SocialPlayer } from "@social/types";
import React, { useMemo, useRef } from "react";
import { useMatch } from "react-router-dom";

import { MainPicture } from "@/components/main_picture/main_picture";
import { useMainPictureUrl } from "@/components/profile/character_icon";
import { FriendsIcon } from "@/components/social/friend_icons";
import { GLOBAL_CHAT_FOLDED_KEY, GlobalChat } from "@/components/social/global_chat";
import { SocialMessages } from "@/components/social/social.messages";
import { TwitchGlyph } from "@/components/twitch/twitch";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useGlobalUnread } from "@/lib/social/global_chat_seen";
import { useFriendUids } from "@/lib/social/use_friends";
import { useSocial } from "@/lib/social/use_social";
import { useTwitchStreams } from "@/lib/twitch/use_twitch";
import { type PanelTab, OnlinePlayers, TAB_KEY } from "@/pages/home/overview/online_players/online_players";
import { TournamentRail } from "@/pages/tournaments/tournament_rail";

import styles from "./players_rail.module.css";
import { type EdgeSizes, clampWidth, ResizeEdge } from "./resize_edge";
import { ShellMessages as Messages } from "./shell.messages";
import { useFoldMotion } from "./use_fold_motion";
import { WindowDragStrip } from "./window_drag_strip";

/** The player's choice, remembered on this computer: `auto` folds the rail in a narrow window. */
type RailChoice = "auto" | "open" | "folded";
const RAIL_KEY = "PLAYERS_RAIL";
/** The open width, dragged on its left edge (resize_edge.tsx): the width it had before is the least. */
const RAIL_WIDTH_KEY = "PLAYERS_RAIL_WIDTH";
const RAIL_SIZES: EdgeSizes = { min: 272, max: 480, folded: 60 };

/** Narrower than this, the rail folds by itself (until the player opens it). */
const NARROW = "(max-width: 1149px)";

/**
 * The right column on every page (docs/design/launcher-redesign.md §2): the Online / Friends panel that was on Home.
 * It folds to a strip of the friends online (a click opens a chat with one); unread messages count on the open button,
 * and the friends button opens it on the Friends tab. Folded, the buttons and stock icons keep the open panel's small
 * sizes (30 px buttons, 20 px icons).
 */
export const PlayersRail = React.memo(function PlayersRail() {
  const [choice, setChoice] = useLocalStorage<RailChoice>(RAIL_KEY, "auto");
  const narrow = useMediaQuery(NARROW);
  const folded = choice === "folded" || (choice === "auto" && narrow);
  const [storedWidth, setWidth] = useLocalStorage(RAIL_WIDTH_KEY, RAIL_SIZES.min);
  const width = clampWidth(storedWidth, RAIL_SIZES);
  const asideRef = useRef<HTMLElement>(null);
  useFoldMotion(asideRef, folded, { open: width, folded: RAIL_SIZES.folded });
  // Before the rail in both its forms, so a drag goes on when the rail folds or opens under it.
  const edge = (
    <ResizeEdge
      side="right"
      width={width}
      folded={folded}
      sizes={RAIL_SIZES}
      testId="rail-edge"
      onChange={(next) => {
        if (next === null) {
          setChoice("folded");
        } else {
          setChoice("open");
          setWidth(next);
        }
      }}
    />
  );
  // The global chat under the list (docs/design/global-chat.md), once the social stream is set up.
  const chatOn = useSocial((s) => s.state.status !== "off");
  // The panel reads its tab from this computer's storage when it mounts, which opening the rail does.
  const openOn = (tab: PanelTab) => {
    try {
      localStorage.setItem(TAB_KEY, JSON.stringify(tab));
    } catch {
      // Opens on the tab it had.
    }
    setChoice("open");
  };
  // On a tournament's page the rail is the tournament's: its feed and its people (tournaments.md decision 32).
  const tournament = useMatch("/main/tournaments/:code/*")?.params.code;
  if (folded) {
    return (
      <>
        {edge}
        <FoldedRail
          asideRef={asideRef}
          onOpen={() => setChoice("open")}
          onOpenFriends={() => openOn("friends")}
          onOpenChat={
            chatOn && !tournament
              ? () => {
                  try {
                    localStorage.setItem(GLOBAL_CHAT_FOLDED_KEY, JSON.stringify(false));
                  } catch {
                    // Opens folded as it was.
                  }
                  setChoice("open");
                }
              : undefined
          }
        />
      </>
    );
  }
  const fold = (
    <Tooltip title={Messages.hidePlayers()} placement="top" disableInteractive={true}>
      <IconButton
        size="small"
        className={styles.foldButton}
        aria-label={Messages.hidePlayers()}
        data-testid="rail-fold"
        onClick={() => setChoice("folded")}
      >
        <KeyboardDoubleArrowRightRoundedIcon fontSize="small" />
      </IconButton>
    </Tooltip>
  );
  return (
    <>
      {edge}
      <aside ref={asideRef} className={styles.rail} style={{ width }} data-testid="players-rail">
        {tournament ? (
          <TournamentRail code={tournament.toUpperCase()} className={styles.block} trailing={fold} />
        ) : (
          <OnlinePlayers className={styles.block} trailing={fold} />
        )}
        {/* (Not beside a tournament's own chats, which are in the chat bar.) */}
        {chatOn && !tournament && <GlobalChat />}
        {/* Over the top of the tabs, above their names; the icons start lower. */}
        <WindowDragStrip height={12} />
      </aside>
    </>
  );
});

const FoldedRail = ({
  asideRef,
  onOpen,
  onOpenFriends,
  onOpenChat,
}: {
  asideRef: React.RefObject<HTMLElement>;
  onOpen: () => void;
  onOpenFriends: () => void;
  /** Opens the rail with the global chat unfolded (none while the chat isn't there). */
  onOpenChat?: () => void;
}) => {
  const online = useSocial((s) => s.state.online);
  const conversations = useSocial((s) => s.state.conversations);
  const openTab = useSocial((s) => s.openTab);
  const friendUids = useFriendUids();
  const friendsOnline = useMemo(() => online.filter((p) => friendUids.has(p.uid)), [online, friendUids]);
  // Read once here for every picture (each read it on its own before).
  const streams = useTwitchStreams();
  const streaming = useMemo(() => new Set(streams.map((s) => s.uid)), [streams]);
  const unread = Object.values(conversations).reduce((n, c) => n + c.unread, 0);
  const chatUnread = useGlobalUnread();
  return (
    <aside ref={asideRef} className={styles.folded} data-testid="players-rail-folded">
      <Tooltip title={Messages.showPlayers()} placement="left">
        <IconButton
          size="small"
          className={styles.foldButton}
          aria-label={Messages.showPlayers()}
          data-testid="rail-open"
          onClick={onOpen}
        >
          <KeyboardDoubleArrowLeftRoundedIcon fontSize="small" />
          {unread > 0 && <span className={styles.unread}>{unread}</span>}
        </IconButton>
      </Tooltip>
      <Tooltip title={SocialMessages.friends()} placement="left">
        <IconButton
          size="small"
          className={styles.foldButton}
          aria-label={SocialMessages.friends()}
          data-testid="rail-open-friends"
          onClick={onOpenFriends}
        >
          <FriendsIcon fontSize="small" />
        </IconButton>
      </Tooltip>
      {onOpenChat && (
        <Tooltip title={SocialMessages.globalChat()} placement="left">
          <IconButton
            size="small"
            className={styles.foldButton}
            aria-label={SocialMessages.globalChat()}
            data-testid="rail-open-chat"
            onClick={onOpenChat}
          >
            <ChatBubbleOutlineRoundedIcon fontSize="small" />
            {chatUnread > 0 && <span className={styles.unread}>{chatUnread}</span>}
          </IconButton>
        </Tooltip>
      )}
      {friendsOnline.map((p) => (
        <FriendPicture key={p.uid} player={p} live={streaming.has(p.uid)} onClick={() => openTab(p.uid, true)} />
      ))}
      {/* Its 12 px over the first button. */}
      <WindowDragStrip height={12} />
    </aside>
  );
};

/** `live`: live on Twitch, the logo over the picture's top-right corner (no room for it beside a name here). */
const FriendPicture = ({ player, live, onClick }: { player: SocialPlayer; live: boolean; onClick: () => void }) => {
  const url = useMainPictureUrl(player.main, player.mainIcon);
  return (
    <Tooltip title={player.displayName} placement="left">
      <button type="button" className={styles.friend} onClick={onClick} aria-label={player.displayName}>
        <MainPicture url={url ?? null} size={20} />
        <span className={styles.onlineDot} />
        {live && <TwitchGlyph size={13} className={styles.twitchCorner} />}
      </button>
    </Tooltip>
  );
};
