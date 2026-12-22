import ForumOutlinedIcon from "@mui/icons-material/ForumOutlined";
import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import SettingsOutlinedIcon from "@mui/icons-material/SettingsOutlined";
import Button from "@mui/material/Button";
import { clsx } from "clsx";
import React from "react";
import { useNavigate } from "react-router-dom";

import { GlobalChatBody } from "@/components/social/global_chat";
import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useFriendsModal } from "@/lib/social/use_friends_modal";
import { findPlayer, useSocial } from "@/lib/social/use_social";

import styles from "./chat_page.module.css";

/** Dedicated full-page Global Chat tab so players can chat cleanly without needing the right sidebar. */
export const ChatPage = React.memo(function ChatPage() {
  const navigate = useNavigate();
  const user = useAccount((s) => s.user);
  const hasPlayKey = useAccount((s) => s.userData?.playKey != null);
  const state = useSocial((s) => s.state);
  const status = state.status;
  const statusMessage = state.message;
  const onlineCount = state.online.length;
  const tabs = useSocial((s) => s.tabs);
  const openTab = useSocial((s) => s.openTab);
  const openFriends = useFriendsModal((s) => s.openModal);
  const openLogin = useLoginModal((s) => s.openModal);

  const online = status === "online" && user != null && hasPlayKey;
  const unreadTotal = Object.entries(state.conversations).reduce(
    (sum, [uid, conv]) => (state.ignored.includes(uid) ? sum : sum + conv.unread),
    0,
  );

  return (
    <div className={styles.page} data-testid="chat-page">
      <div className={styles.head}>
        <div className={styles.titleGroup}>
          <span className={styles.titleIcon} aria-hidden="true">
            <ForumOutlinedIcon />
          </span>
          <div>
            <h1 className={styles.title}>Global Chat</h1>
            <div className={styles.sub}>
              <span className={clsx(styles.dot, online && styles.dotOn)} aria-hidden="true" />
              <span>
                {online
                  ? `${onlineCount} players online`
                  : !user
                  ? "Sign in to chat with players online"
                  : !hasPlayKey
                  ? "Set up your online profile to chat"
                  : statusMessage || "Connecting to chat..."}
              </span>
            </div>
          </div>
        </div>
        <div className={styles.actions}>
          <Button
            variant="outlined"
            color="inherit"
            startIcon={<PeopleAltOutlinedIcon />}
            onClick={() => openFriends("friends")}
            data-testid="chat-open-friends"
          >
            Friends{unreadTotal > 0 ? ` (${unreadTotal} DM)` : ""}
          </Button>
          <Button
            variant="outlined"
            color="inherit"
            startIcon={<SettingsOutlinedIcon />}
            onClick={() => navigate("/settings")}
            data-testid="chat-open-settings"
          >
            Settings
          </Button>
        </div>
      </div>

      {tabs.length > 0 && (
        <div className={styles.dmStrip} aria-label="Direct messages">
          <span className={styles.dmLabel}>Direct Chats</span>
          {tabs.map((tab) => {
            const player = tab.player ?? findPlayer(state, tab.uid);
            const unread = state.conversations[tab.uid]?.unread ?? 0;
            return (
              <button
                key={tab.uid}
                type="button"
                className={styles.dmChip}
                onClick={() => openTab(tab.uid, true, player)}
              >
                <span>{player?.displayName ?? tab.uid}</span>
                {unread > 0 && <span className={styles.dmUnread}>{unread}</span>}
              </button>
            );
          })}
        </div>
      )}

      <div className={styles.chatCard}>
        {!user ? (
          <div className={styles.notice}>
            <div className={styles.noticeInner}>
              <p>Sign in with your account to read and send messages in Global Chat.</p>
              <Button variant="contained" onClick={openLogin}>
                Log in
              </Button>
            </div>
          </div>
        ) : !hasPlayKey ? (
          <div className={styles.notice}>
            <div className={styles.noticeInner}>
              <p>Finish setting up your online play key on the Play tab to join Global Chat.</p>
              <Button variant="contained" onClick={() => navigate("/main/play")}>
                Go to Play
              </Button>
            </div>
          </div>
        ) : status === "off" ? (
          <div className={styles.notice}>
            <div className={styles.noticeInner}>
              <p>{statusMessage || "Global Chat is currently offline."}</p>
            </div>
          </div>
        ) : (
          <GlobalChatBody />
        )}
      </div>
    </div>
  );
});
