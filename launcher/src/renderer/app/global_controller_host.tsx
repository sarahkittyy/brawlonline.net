import ArrowBackRoundedIcon from "@mui/icons-material/ArrowBackRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import SettingsOutlinedIcon from "@mui/icons-material/SettingsOutlined";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import React, { useEffect } from "react";
import { useLocation, useNavigate } from "react-router-dom";

import { getTopFocusable } from "@/lib/hooks/spatial_nav";
import { useControllerFocus } from "@/lib/hooks/use_controller_focus";
import { useGamepadNav } from "@/lib/hooks/use_gamepad_nav";
import { useLastPage } from "@/lib/hooks/use_last_page";
import { useFriendsModal } from "@/lib/social/use_friends_modal";
import { OnlinePlayers } from "@/pages/home/overview/online_players/online_players";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";

import { ControllerFocusRing } from "./controller_focus_ring";
import styles from "./global_controller_host.module.css";

const noop = () => {};

/**
 * Global controller shortcut listener and Friends overlay rendered across all routes (/main, /settings, /landing)
 * so Y/- opens the Friends list and Start/+ opens or closes Settings from anywhere without a keyboard.
 */
export const GlobalControllerHost = React.memo(function GlobalControllerHost() {
  const location = useLocation();
  const navigate = useNavigate();
  const lastPage = useLastPage();
  const open = useFriendsModal((s) => s.open);
  const tab = useFriendsModal((s) => s.tab);
  const closeModal = useFriendsModal((s) => s.closeModal);
  const toggleModal = useFriendsModal((s) => s.toggle);

  const controllerMode = useSettingsControllerMode();
  const inSettings = location.pathname.startsWith("/settings");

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
    onFriends: () => toggleModal("friends"),
    onMenu: toggleSettings,
  });

  // Ensure entering Settings on a controller lands focus inside the Settings screen right away.
  useEffect(() => {
    if (!inSettings) {
      return;
    }
    const frame = requestAnimationFrame(() => {
      const top = getTopFocusable(document.body);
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
      {inSettings && controllerMode && !open && (
        <div className={styles.settingsBar} data-testid="settings-controller-bar">
          <button type="button" className={styles.settingsPillBtn} onClick={() => toggleModal("friends")}>
            <PeopleAltOutlinedIcon fontSize="small" />
            <span>Friends</span>
            <kbd className={styles.settingsKey}>Y / -</kbd>
          </button>
          <button type="button" className={styles.settingsPillBtn} onClick={toggleSettings}>
            <ArrowBackRoundedIcon fontSize="small" />
            <span>Back to Menu</span>
            <kbd className={styles.settingsKey}>Start / +</kbd>
          </button>
        </div>
      )}
      <Dialog
        open={open}
        onClose={closeModal}
        maxWidth="sm"
        fullWidth={true}
        PaperProps={{ className: styles.paper }}
        data-testid="global-friends-dialog"
      >
        <div className={styles.header}>
          <div className={styles.headerLeft}>
            <PeopleAltOutlinedIcon fontSize="small" color="primary" />
            <h2 className={styles.title}>Friends & Players</h2>
            <span className={styles.hint}>Y / - : Toggle · B : Close</span>
          </div>
          <div className={styles.headerActions}>
            {!inSettings && (
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                startIcon={<SettingsOutlinedIcon fontSize="small" />}
                onClick={toggleSettings}
              >
                Settings (Start / +)
              </Button>
            )}
            <IconButton size="small" aria-label="Close friends" onClick={closeModal}>
              <CloseRoundedIcon fontSize="small" />
            </IconButton>
          </div>
        </div>
        <div className={styles.body}>
          <OnlinePlayers initialTab={tab} />
        </div>
      </Dialog>
    </>
  );
});
