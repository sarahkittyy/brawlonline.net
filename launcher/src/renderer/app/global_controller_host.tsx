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

import { GLOBAL_CHAT_DEFAULT_SHARE, GLOBAL_CHAT_HEIGHT_KEY, GlobalChatBody } from "@/components/social/global_chat";
import { getTopFocusable } from "@/lib/hooks/spatial_nav";
import { useAccount } from "@/lib/hooks/use_account";
import { useControllerFocus } from "@/lib/hooks/use_controller_focus";
import { useGamepadNav } from "@/lib/hooks/use_gamepad_nav";
import { useLastPage } from "@/lib/hooks/use_last_page";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useGlobalUnread } from "@/lib/social/global_chat_seen";
import { useFriendsModal } from "@/lib/social/use_friends_modal";
import { useSocial } from "@/lib/social/use_social";
import { OnlinePlayers } from "@/pages/home/overview/online_players/online_players";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";

import { ControllerFocusRing } from "./controller_focus_ring";
import styles from "./global_controller_host.module.css";
import { clampWidth, RAIL_SIZES, RAIL_WIDTH_KEY, ResizeEdge } from "./shell/resize_edge";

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
  const [storedRailWidth, setRailWidth] = useLocalStorage(RAIL_WIDTH_KEY, RAIL_SIZES.min);
  const railWidth = clampWidth(storedRailWidth, RAIL_SIZES);
  const railCssWidth = `min(${railWidth}px, 92vw)`;
  const [chatShare, setChatShare] = useLocalStorage<number>(GLOBAL_CHAT_HEIGHT_KEY, GLOBAL_CHAT_DEFAULT_SHARE);
  const heightShare = Number.isFinite(chatShare) ? Math.min(0.9, Math.max(0.1, chatShare)) : GLOBAL_CHAT_DEFAULT_SHARE;
  const drawerBodyRef = React.useRef<HTMLDivElement>(null);
  const chatPaneRef = React.useRef<HTMLDivElement>(null);
  const inSettings = location.pathname.startsWith("/settings");

  const startChatDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    const pane = chatPaneRef.current;
    const body = drawerBodyRef.current;
    if (!pane || !body) {
      return;
    }
    e.preventDefault();
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    const startY = e.clientY;
    const startHeight = pane.getBoundingClientRect().height;
    const bodyHeight = body.getBoundingClientRect().height;
    const move = (ev: PointerEvent) => {
      if (bodyHeight <= 0) {
        return;
      }
      const nextHeight = startHeight - (ev.clientY - startY);
      setChatShare(Math.min(0.9, Math.max(0.1, nextHeight / bodyHeight)));
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  useEffect(() => {
    document.documentElement.style.setProperty("--right-drawer-width", railCssWidth);
    return () => {
      document.documentElement.style.removeProperty("--right-drawer-width");
    };
  }, [railCssWidth]);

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
      {controllerMode && open && (
        <div className={styles.drawerResize} style={{ right: railCssWidth }}>
          <ResizeEdge
            side="right"
            width={railWidth}
            folded={false}
            sizes={{ ...RAIL_SIZES, foldSnap: 0 }}
            testId="social-drawer-edge"
            onChange={(next) => setRailWidth(next ?? RAIL_SIZES.min)}
          />
        </div>
      )}
      {controllerMode && (
        <Drawer
          variant="persistent"
          anchor="right"
          open={open}
          onClose={closeModal}
          PaperProps={{ ref: drawerPaperRef, className: styles.drawerPaper, style: { width: railCssWidth } }}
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
          <div ref={drawerBodyRef} className={styles.drawerBody}>
            <div className={styles.friendsPane}>
              <OnlinePlayers initialTab={tab} className={styles.friendsBlock} />
            </div>
            <div
              ref={chatPaneRef}
              className={styles.chatPane}
              style={{ height: `${heightShare * 100}%` }}
              data-nav-row=""
            >
              <div
                className={styles.chatResize}
                role="separator"
                aria-orientation="horizontal"
                aria-label="Resize Global Chat"
                onPointerDown={startChatDrag}
                data-testid="global-chat-drawer-resize"
              />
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
