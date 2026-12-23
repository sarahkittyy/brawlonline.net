import { DISCORD_INVITE_URL, PRODUCT_NAME } from "@common/product";
import ArrowBackRoundedIcon from "@mui/icons-material/ArrowBackRounded";
import BugReportOutlinedIcon from "@mui/icons-material/BugReportOutlined";
import GamepadOutlinedIcon from "@mui/icons-material/GamepadOutlined";
import LoginRoundedIcon from "@mui/icons-material/LoginRounded";
import NotificationsOffOutlinedIcon from "@mui/icons-material/NotificationsOffOutlined";
import NotificationsOutlinedIcon from "@mui/icons-material/NotificationsOutlined";
import PaletteOutlinedIcon from "@mui/icons-material/PaletteOutlined";
import log from "electron-log";
import React, { useState } from "react";

import { BugReportDialog } from "@/app/header/bug_report/bug_report_button";
import { HeaderMessages } from "@/app/header/header.messages";
import { UserMenu } from "@/app/header/user_menu/user_menu";
import { DiscordIcon } from "@/components/discord_icon";
import { useOpenThemeColorPicker } from "@/components/theme_color_picker/use_theme_color_picker";
import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { useAccount } from "@/lib/hooks/use_account";
import { useAppUpdate } from "@/lib/hooks/use_app_update";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useNotificationSounds } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";
import { useServices } from "@/services";

import styles from "./left_menu_drawer.module.css";

/**
 * Integrated left panel content rendered inside controller-mode Settings:
 * slanted Brawl Online logo (checks updates), player profile card, and quick menu actions
 * (Back to Menu, Customize Launcher, Report a bug, Mute/Unmute, Discord).
 */
export const MenuPanelContent = React.memo(function MenuPanelContent({ onClose }: { onClose: () => void }) {
  const currentUser = useAccount((s) => s.user);
  const openLogin = useLoginModal((s) => s.openModal);
  const openThemeColorPicker = useOpenThemeColorPicker();
  const { showInfo, showError } = useToasts();
  const [soundsOn, setSoundsOn] = useNotificationSounds();
  const [controllerMode, setControllerMode] = useSettingsControllerMode();
  const [bugOpen, setBugOpen] = useState(false);

  const { dolphinService } = useServices();
  const { updateDolphin } = useDolphinActions(dolphinService);
  const { checkForAppUpdates } = useAppUpdate();
  const [checkingUpdates, setCheckingUpdates] = useState(false);

  const checkUpdates = async () => {
    if (checkingUpdates) {
      return;
    }
    setCheckingUpdates(true);
    try {
      const result = await checkForAppUpdates();
      if (result && !result.updateAvailable) {
        showInfo(HeaderMessages.noUpdateAvailable());
      }
      await updateDolphin();
    } catch (err) {
      log.error(err);
      showError(HeaderMessages.failedToGetUpdates());
    } finally {
      setCheckingUpdates(false);
    }
  };

  return (
    <div className={styles.panel}>
      <div className={styles.top}>
        <div className={styles.logoStack}>
          <button
            type="button"
            className={styles.logo}
            onClick={() => void checkUpdates()}
            disabled={checkingUpdates}
            aria-label={checkingUpdates ? HeaderMessages.checkingForUpdates() : HeaderMessages.checkForUpdates()}
            data-testid="left-menu-logo"
          >
            <span className={styles.wordmark} aria-hidden="true">
              {PRODUCT_NAME}
            </span>
          </button>
          <span className={styles.version}>v{__VERSION__}</span>
        </div>
      </div>

      <button type="button" className={styles.menuItem} onClick={onClose} data-testid="left-menu-settings">
        <ArrowBackRoundedIcon className={styles.menuIcon} fontSize="small" />
        <span className={styles.menuLabel}>Back to Menu</span>
      </button>

      <div className={styles.profileSection}>
        {currentUser ? (
          <UserMenu user={currentUser} handleError={showError} variant="sidebar" />
        ) : (
          <button type="button" className={styles.loginBtn} onClick={openLogin} data-testid="left-menu-login">
            <LoginRoundedIcon fontSize="small" />
            <span>{HeaderMessages.logIn()}</span>
          </button>
        )}
      </div>

      <div className={styles.divider} />

      <div className={styles.menuSection}>
        <button
          type="button"
          className={styles.menuItem}
          onClick={openThemeColorPicker}
          data-testid="left-menu-customize"
        >
          <PaletteOutlinedIcon className={styles.menuIcon} fontSize="small" />
          <span className={styles.menuLabel}>Customize Launcher</span>
        </button>

        <button type="button" className={styles.menuItem} onClick={() => setBugOpen(true)} data-testid="left-menu-bug">
          <BugReportOutlinedIcon className={styles.menuIcon} fontSize="small" />
          <span className={styles.menuLabel}>Report a bug</span>
        </button>

        <button
          type="button"
          className={styles.menuItem}
          onClick={() => setControllerMode(!controllerMode)}
          aria-pressed={controllerMode}
          data-testid="left-menu-controller-mode"
        >
          <GamepadOutlinedIcon className={styles.menuIcon} fontSize="small" />
          <span className={styles.menuLabel}>Controller Mode</span>
        </button>

        <button
          type="button"
          className={styles.menuItem}
          onClick={() => void setSoundsOn(!soundsOn)}
          aria-pressed={!soundsOn}
          data-testid="left-menu-sounds"
        >
          {soundsOn ? (
            <NotificationsOutlinedIcon className={styles.menuIcon} fontSize="small" />
          ) : (
            <NotificationsOffOutlinedIcon className={styles.menuIcon} fontSize="small" />
          )}
          <span className={styles.menuLabel}>{soundsOn ? "Mute" : "Unmute"}</span>
        </button>

        <a
          href={DISCORD_INVITE_URL}
          target="_blank"
          rel="noopener noreferrer"
          className={styles.menuItem}
          data-testid="left-menu-discord"
        >
          <DiscordIcon className={styles.discordIcon} fontSize="small" />
          <span className={styles.menuLabel}>{HeaderMessages.discord()}</span>
        </a>
      </div>

      <div className={styles.footerHint}>Start / + or B: Back to Menu</div>
      <BugReportDialog open={bugOpen} onClose={() => setBugOpen(false)} />
    </div>
  );
});
