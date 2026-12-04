import ButtonBase from "@mui/material/ButtonBase";
import DialogContentText from "@mui/material/DialogContentText";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import log from "electron-log";
import React from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";
import { MAIN_PICTURE_HOVER, MainPicture } from "@/components/main_picture/main_picture";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useAccount } from "@/lib/hooks/use_account";
import { useAccountDialogs } from "@/lib/hooks/use_account_dialogs";
import { useAppStore } from "@/lib/hooks/use_app_store";
import { useMainPictures } from "@/lib/hooks/use_main_pictures";
import { useOwnProfileHint } from "@/lib/hooks/use_own_profile_hint";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import { useEnableRankDisplay } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useTwitchHint } from "@/lib/twitch/use_twitch";
import { useServices } from "@/services";
import type { AuthUser } from "@/services/auth/types";
import { SessionExpiredError } from "@/services/auth/types";

import { AddAccountDialog } from "../account_switcher/add_account_dialog";
import { SwitchAccountDialog } from "../account_switcher/switch_account_dialog";
import { ActivateOnlineDialog } from "../activate_online_dialog";
import { UserInfo } from "../user_info/user_info";
import { VerifyEmailDialog } from "../verify_email_dialog";
import { UserMenuMessages as Messages } from "./user_menu.messages";
import styles from "./user_menu.module.css";

const MAX_ACCOUNTS = 5;

/**
 * The account in the header: clicking it opens the player's own profile, whose footer has Switch account and Log out
 * (and Activate online play / Verify email until they're done). Those dialogs are here (use_account_dialogs.ts).
 */
export const UserMenu = ({
  user,
  handleError,
  variant = "header",
}: {
  user: AuthUser;
  handleError: (error: any) => void;
  /**
   * `sidebar`: the sidebar's card (docs/design/launcher-redesign.md): picture, name and code, rank emblem. `folded`:
   * the folded sidebar's (§14): the picture alone in the card's box, the name and code in its tooltip.
   */
  variant?: "header" | "sidebar" | "folded";
}) => {
  const { authService, backendService, dolphinService } = useServices();
  const userData = useAccount((store) => store.userData);
  const displayName = useAccount((store) => store.displayName);
  const loading = useAccount((store) => store.loading);
  const serverError = useAccount((store) => store.serverError);
  const accounts = useAccount((store) => store.accounts);
  const activeAccountId = useAccount((store) => store.activeAccountId);
  const setAccounts = useAccount((store) => store.setAccounts);
  const setActiveAccountId = useAccount((store) => store.setActiveAccountId);
  const netplayOpened = useDolphinStore((store) => store.netplayOpened);
  const { showSuccess, showError } = useToasts();
  const openProfile = useProfileView((store) => store.open);
  const ownProfileOpened = useOwnProfileHint((store) => store.opened);
  const rankedProfile = useAccount((store) => store.userData?.rankedNetplayProfile);
  // Settings > Appearance's "Show Ranking on Home Page" hides this badge too (Sarah's board).
  const [showRank] = useEnableRankDisplay();
  const accountDialog = useAccountDialogs((store) => store.open);
  const closeAccountDialog = useAccountDialogs((store) => store.close);

  const [openAddAccountDialog, setOpenAddAccountDialog] = React.useState(false);
  const [switching, setSwitching] = React.useState(false);
  const [reAuthEmail, setReAuthEmail] = React.useState<string | undefined>();
  const isOnline = useAppStore((state) => state.isOnline);

  // Pictures: each account's primary main's stock icon (MainPicture). The other accounts' profiles only while Switch
  // account is open.
  const switchOpen = accountDialog === "switch";
  const ownPicture = useMainPictures([user.uid], isOnline)[user.uid];
  const pictures = {
    ...useMainPictures(
      accounts.filter((a) => a.id !== user.uid).map((a) => a.id),
      isOnline && switchOpen,
    ),
    [user.uid]: ownPicture,
  };

  const onLogout = async () => {
    try {
      await authService.logout();
    } catch (err) {
      log.error(err);
      handleError(err);
    } finally {
      closeAccountDialog();
    }
  };

  // Get multi-account service
  const multiAccountService = authService.getMultiAccountService();

  // Handle account switch
  const handleSwitchAccount = async (accountId: string) => {
    if (switching) {
      return;
    }

    // A Dolphin open without a game closes; one in a game would log in as the other account.
    if (netplayOpened && !(await dolphinService.closeNetplayIfIdle().catch(() => false))) {
      showError(Messages.closeDolphinToSwitchAccounts());
      return;
    }

    setSwitching(true);

    try {
      await multiAccountService.switchAccount(accountId);

      // Update local state
      const accountsList = multiAccountService.getAccounts();
      const activeId = multiAccountService.getActiveAccountId();
      setAccounts(accountsList);
      setActiveAccountId(activeId);

      const account = accountsList.find((acc) => acc.id === accountId);
      if (account) {
        showSuccess(Messages.switchedTo(account.displayName || account.id));
      }
      closeAccountDialog();

      // Refresh user data for new account
      await backendService.fetchUserData().catch(() => {
        // Ignore errors here - user data will be fetched by other listeners
      });
    } catch (err: any) {
      // Check if session expired
      if (err instanceof SessionExpiredError) {
        // Show login dialog with pre-filled email
        closeAccountDialog();
        setReAuthEmail(err.email);
        setOpenAddAccountDialog(true);
      } else {
        showError(err?.message || Messages.failedToSwitchAccount());
        log.error("Failed to switch account:", err);
      }
    } finally {
      setSwitching(false);
    }
  };

  // Handle add account
  const handleAddAccount = () => {
    if (accounts.length >= MAX_ACCOUNTS) {
      showError(Messages.maxAccountsReached(MAX_ACCOUNTS));
      return;
    }

    closeAccountDialog();
    setOpenAddAccountDialog(true);
  };

  // Handle remove account
  const handleRemoveAccount = async (accountId: string) => {
    try {
      const account = accounts.find((acc) => acc.id === accountId);
      await multiAccountService.removeAccount(accountId);

      // Update local state
      const accountsList = multiAccountService.getAccounts();
      const activeId = multiAccountService.getActiveAccountId();
      setAccounts(accountsList);
      setActiveAccountId(activeId);

      if (account) {
        showSuccess(Messages.accountRemoved(account.displayName || account.id));
      }
    } catch (err: any) {
      showError(err?.message || Messages.failedToRemoveAccount());
      log.error("Failed to remove account:", err);
    }
  };

  let isUserErrorMessage: boolean = false;
  let errMessage: string | undefined = undefined;
  if (!isOnline) {
    errMessage = Messages.offline();
  } else if (serverError) {
    errMessage = Messages.serverError();
  } else if (!userData?.playKey) {
    errMessage = Messages.onlineActivationRequired();
    isUserErrorMessage = true;
  } else if (!user?.emailVerified) {
    errMessage = Messages.emailVerificationRequired();
    isUserErrorMessage = true;
  }

  // Until this client's player has clicked their own profile's edit pencil: the name glows gold, then the pencil.
  // A typed Twitch handle never connected brings it back (lib/twitch/use_twitch.ts).
  const twitchHint = useTwitchHint();
  const glowProfile = (!ownProfileOpened || twitchHint) && !!userData?.playKey && !errMessage && !loading;

  const card = (
    <ButtonBase
      onClick={() => openProfile({ uid: user.uid, displayName, connectCode: userData?.playKey?.connectCode })}
      className={clsx(
        variant === "header" ? styles.userInfoButton : styles.sidebarCard,
        variant === "folded" && styles.foldedCard,
        MAIN_PICTURE_HOVER,
        glowProfile && styles.profileGlow,
      )}
      aria-label={variant === "folded" ? displayName : undefined}
      data-testid="user-card"
    >
      {variant === "folded" ? (
        <MainPicture url={loading ? undefined : ownPicture} size={32} pencil={true} error={isUserErrorMessage} />
      ) : variant === "sidebar" ? (
        <>
          <MainPicture url={loading ? undefined : ownPicture} size={32} pencil={true} error={isUserErrorMessage} />
          <span className={styles.sidebarText}>
            <span className={styles.sidebarName}>{displayName}</span>
            {!loading && (
              <span className={clsx(styles.sidebarCode, errMessage && styles.sidebarError)}>
                {errMessage ?? userData?.playKey?.connectCode}
              </span>
            )}
          </span>
          {showRank && rankedProfile && !errMessage && (
            <span className={styles.sidebarRank}>
              <RankBadge rank={rankedProfile.rank ?? null} setsToPlace={rankedProfile.setsToPlace} size="inline" />
            </span>
          )}
        </>
      ) : (
        <UserInfo
          displayName={displayName}
          picture={ownPicture}
          connectCode={userData?.playKey?.connectCode}
          errorBorder={isUserErrorMessage}
          errorMessage={errMessage}
          loading={loading}
        />
      )}
    </ButtonBase>
  );

  return (
    <div>
      {variant === "folded" ? (
        <Tooltip
          title={
            <span className={styles.foldedTip}>
              <span>{displayName}</span>
              {!loading && (errMessage ?? userData?.playKey?.connectCode) && (
                <span className={styles.sidebarCode}>{errMessage ?? userData?.playKey?.connectCode}</span>
              )}
            </span>
          }
          placement="right"
          disableInteractive={true}
        >
          {card}
        </Tooltip>
      ) : (
        card
      )}

      <SwitchAccountDialog
        open={switchOpen}
        onClose={closeAccountDialog}
        accounts={accounts}
        pictures={pictures}
        activeAccountId={activeAccountId}
        onSwitchAccount={handleSwitchAccount}
        onAddAccount={handleAddAccount}
        onRemoveAccount={handleRemoveAccount}
        switching={switching}
      />
      <VerifyEmailDialog open={accountDialog === "verify"} onClose={closeAccountDialog} />
      <ActivateOnlineDialog
        open={accountDialog === "activate"}
        onClose={closeAccountDialog}
        onSubmit={closeAccountDialog}
      />
      <ConfirmationModal
        title={Messages.areYouSureYouWantToLogout()}
        confirmText={Messages.logout()}
        open={accountDialog === "logout"}
        onClose={closeAccountDialog}
        onSubmit={onLogout}
        fullWidth={false}
      >
        <DialogContentText>{Messages.youWillNeedToLogInAgain()}</DialogContentText>
      </ConfirmationModal>

      {/* Multi-Account Dialogs */}
      <AddAccountDialog
        open={openAddAccountDialog}
        onClose={() => {
          setOpenAddAccountDialog(false);
          setReAuthEmail(undefined);
        }}
        onSuccess={() => {
          if (multiAccountService) {
            const accountsList = multiAccountService.getAccounts();
            const activeId = multiAccountService.getActiveAccountId();
            setAccounts(accountsList);
            setActiveAccountId(activeId);
          }
          setReAuthEmail(undefined);
        }}
        defaultEmail={reAuthEmail}
      />
    </div>
  );
};
