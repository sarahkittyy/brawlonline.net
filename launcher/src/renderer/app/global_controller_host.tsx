import ChevronLeftRoundedIcon from "@mui/icons-material/ChevronLeftRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import ForumOutlinedIcon from "@mui/icons-material/ForumOutlined";
import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import SettingsOutlinedIcon from "@mui/icons-material/SettingsOutlined";
import Drawer from "@mui/material/Drawer";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import React, { useEffect } from "react";
import { useLocation, useNavigate } from "react-router-dom";

import { GlobalChatBody } from "@/components/social/global_chat";
import { getTopFocusable } from "@/lib/hooks/spatial_nav";
import { useAccount } from "@/lib/hooks/use_account";
import { useControllerFocus } from "@/lib/hooks/use_controller_focus";
import { useGamepadNav } from "@/lib/hooks/use_gamepad_nav";
import { useLastPage } from "@/lib/hooks/use_last_page";
import { useGlobalUnread } from "@/lib/social/global_chat_seen";
import { useFriendsModal } from "@/lib/social/use_friends_modal";
import { useSocial } from "@/lib/social/use_social";
import { OnlinePlayers } from "@/pages/home/overview/online_players/online_players";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";

import { ControllerFocusRing } from "./controller_focus_ring";
import styles from "./global_controller_host.module.css";

const noop = () => {};

/**
 * Global controller shortcut listener and pull-out right sidebar for Friends & Global Chat
 * rendered across all routes (/main, /settings, /landing).
 */
export const GlobalControllerHost = React.memo(function GlobalControllerHost() {
  const location = useLocation();
  const navigate = useNavigate();
  const lastPage = useLastPage();
  const open = useFriendsModal((s) => s.open);
  const tab = useFriendsModal((s) => s.tab);
  const closeModal = useFriendsModal((s) => s.closeModal);
  const toggleModal = useFriendsModal((s) => s.toggle);

  const user = useAccount((s) => s.user);
  const hasPlayKey = useAccount((s) => s.userData?.playKey != null);
  const socialStatus = useSocial((s) => s.state.status);
  const incoming = useSocial((s) => s.state.friends.incoming.filter((p) => !s.state.ignored.includes(p.uid)).length);
  const unreadChat = useGlobalUnread();
  const badgeCount = incoming + unreadChat;

  const [controllerMode] = useSettingsControllerMode();
  const inSettings = location.pathname.startsWith("/settings");

  useEffect(() => {
    document.documentElement.toggleAttribute("data-right-drawer-open", controllerMode && open);
    return () => {
      document.documentElement.removeAttribute("data-right-drawer-open");
    };
  }, [controllerMode, open]);

  const toggleSettings = () => {
    if (open) {
      closeModal();
    }
    if (inSettings) {
      navigate(lastPage.startsWith("/settings") ? "/main" : lastPage);
    } else {
      navigate("/settings");
    }
  };

  useGamepadNav({
    onDirection: noop,
    onConfirm: noop,
    onBack: noop,
    onPrevTab: noop,
    onNextTab: noop,
    onFriends: () => {
      toggleModal("friends");
    },
    onMenu: () => {
      toggleSettings();
    },
  });

  const drawerPaperRef = React.useRef<HTMLDivElement | null>(null);
  const prevOpenRef = React.useRef(open);

  const focusFirstInDrawer = React.useCallback(() => {
    const paper = drawerPaperRef.current;
    if (!paper) {
      return;
    }
    const firstPlayer = paper.querySelector<HTMLElement>(
      '[data-testid^="friend-online-"], [data-testid^="friend-incoming-"], [data-testid^="friend-offline-"], [data-testid="online-players"] [role="button"]',
    );
    const target = firstPlayer ?? getTopFocusable(paper);
    if (target) {
      target.focus({ preventScroll: true });
      if (controllerMode) {
        useControllerFocus.getState().bump();
      }
    }
  }, [controllerMode]);

  useEffect(() => {
    const wasOpen = prevOpenRef.current;
    prevOpenRef.current = open;
    if (!controllerMode || !open) {
      return;
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        closeModal();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    const timer = !wasOpen ? window.setTimeout(focusFirstInDrawer, 60) : undefined;
    return () => {
      document.removeEventListener("keydown", onKeyDown);
      if (timer !== undefined) {
        window.clearTimeout(timer);
      }
    };
  }, [controllerMode, open, closeModal, focusFirstInDrawer]);

  // Ensure entering Settings on a controller lands focus inside the Settings screen right away.
  useEffect(() => {
    if (!inSettings) {
      return;
    }
    const frame = requestAnimationFrame(() => {
      const settingsMain = document.querySelector<HTMLElement>('[data-testid="settings-page"]');
      const top = getTopFocusable(settingsMain ?? document.body) ?? getTopFocusable(document.body);
      if (top) {
        top.focus({ preventScroll: true });
        if (controllerMode) {
          useControllerFocus.getState().bump();
        }
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [inSettings, controllerMode]);

  return (
    <>
      <ControllerFocusRing />
      {controllerMode && !open && (
        <Tooltip title="Friends & Global Chat (Y / -)" placement="left">
          <button
            type="button"
            className={styles.pullTab}
            aria-label="Open Friends & Global Chat"
            onClick={() => toggleModal("friends")}
            data-testid="social-pull-tab"
          >
            <ChevronLeftRoundedIcon fontSize="small" />
            <PeopleAltOutlinedIcon fontSize="small" />
            <ForumOutlinedIcon fontSize="small" />
            {badgeCount > 0 && <span className={styles.pullBadge}>{badgeCount}</span>}
          </button>
        </Tooltip>
      )}
      {controllerMode && (
        <Drawer
          variant="persistent"
          anchor="right"
          open={open}
          onClose={closeModal}
          PaperProps={{ ref: drawerPaperRef, className: styles.drawerPaper }}
          SlideProps={{ onEntered: focusFirstInDrawer }}
          data-testid="global-social-drawer"
        >
          <div className={styles.header}>
            <div className={styles.headerLeft}>
              <PeopleAltOutlinedIcon fontSize="small" color="primary" />
              <span className={styles.title}>Friends & Global Chat</span>
            </div>
            <div className={styles.headerActions}>
              {!inSettings && (
                <Tooltip title="Settings (Start / +)" placement="bottom">
                  <IconButton size="small" aria-label="Settings" onClick={toggleSettings}>
                    <SettingsOutlinedIcon fontSize="small" />
                  </IconButton>
                </Tooltip>
              )}
              <IconButton size="small" aria-label="Close sidebar" onClick={closeModal}>
                <CloseRoundedIcon fontSize="small" />
              </IconButton>
            </div>
          </div>
          <div className={styles.drawerBody}>
            <div className={styles.friendsPane}>
              <OnlinePlayers initialTab={tab} className={styles.friendsBlock} />
            </div>
            <div className={styles.chatPane} data-nav-row="">
              <div className={styles.chatHeader}>
                <ForumOutlinedIcon fontSize="small" />
                <span>Global Chat</span>
              </div>
              <div className={styles.chatContent}>
                {!user ? (
                  <div className={styles.chatNotice}>Sign in to read and send messages in Global Chat.</div>
                ) : !hasPlayKey ? (
                  <div className={styles.chatNotice}>Finish online setup to join Global Chat.</div>
                ) : socialStatus === "off" ? (
                  <div className={styles.chatNotice}>Global Chat is currently offline.</div>
                ) : (
                  <GlobalChatBody />
                )}
              </div>
            </div>
          </div>
        </Drawer>
      )}
    </>
  );
});
