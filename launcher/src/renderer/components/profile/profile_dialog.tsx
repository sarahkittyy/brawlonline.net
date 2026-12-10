import BlockRoundedIcon from "@mui/icons-material/BlockRounded";
import ChatBubbleOutlineRoundedIcon from "@mui/icons-material/ChatBubbleOutlineRounded";
import CheckIcon from "@mui/icons-material/Check";
import CloseIcon from "@mui/icons-material/Close";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import MailOutlineRoundedIcon from "@mui/icons-material/MailOutlineRounded";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { clsx } from "clsx";
import React, { useMemo, useState } from "react";

import { FriendPill } from "@/components/social/friend_pill";
import { SocialMessages } from "@/components/social/social.messages";
import { useAccount } from "@/lib/hooks/use_account";
import type { AccountDialog } from "@/lib/hooks/use_account_dialogs";
import { useAccountDialogs } from "@/lib/hooks/use_account_dialogs";
import { useOwnProfileHint } from "@/lib/hooks/use_own_profile_hint";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import { useToasts } from "@/lib/hooks/use_toasts";
import { inviteBlocked, modsRoomInvite, useSocial, waitsForRoom } from "@/lib/social/use_social";
import { useSocialActions } from "@/lib/social/use_social_actions";
import { useTwitchHint, useTwitchHintDone, useTwitchStream } from "@/lib/twitch/use_twitch";
import { useServices } from "@/services";
import type { PlayerProfile, ProfileUpdate } from "@/services/backend/types";

import { ProfileMessages as Messages } from "./profile.messages";
import styles from "./profile.module.css";
import type { ProfileEditing } from "./profile_view";
import { ProfileView } from "./profile_view";

/**
 * View Profile (docs/design/profiles.md): anyone's public profile, over whatever page is open. Opened with
 * `useProfileView().open(...)`. Someone else's has Message and Ignore user when logged in with online play
 * set up (the chat's own actions). The player's own has a pencil beside the X: edit mode (name, mains, country,
 * social media), where every change is saved as it is made; a check in its place leaves it. Under it are Switch account
 * and Log out (the header's name opens it: there is no account menu), and Activate online play / Verify email until
 * they're done. Until the player has clicked that pencil once on this client, it glows gold; it glows again for a player
 * with a typed Twitch handle never connected, and then Connect account in edit mode (docs/design/twitch-live.md).
 */
export const ProfileDialog = React.memo(function ProfileDialog() {
  const target = useProfileView((s) => s.target);
  const close = useProfileView((s) => s.close);
  return (
    <Dialog open={target != null} onClose={close} maxWidth="xs" fullWidth={true}>
      {target && (
        <ProfileDialogBody uid={target.uid} seedName={target.displayName} game={target.game} onClose={close} />
      )}
    </Dialog>
  );
});

const ProfileDialogBody = ({
  uid,
  seedName,
  game,
  onClose,
}: {
  uid: string;
  seedName?: string;
  /** The ladder it opens on (ProfileTarget.game); else the player's pick. */
  game?: string;
  onClose: () => void;
}) => {
  const { backendService } = useServices();
  const { showSuccess } = useToasts();
  const myUid = useAccount((s) => s.user?.uid);
  const [editMode, setEditMode] = useState(false);
  const editing = useProfileEditing(uid);
  // Fresh each time it opens (the rating changes after every set).
  const { data, error, isLoading } = useQuery({
    queryKey: ["profile", uid],
    queryFn: () => backendService.fetchProfile(uid),
    refetchOnMount: "always",
  });
  const own = myUid != null && myUid === uid;
  // The game whose Ranked shows (docs/design/profiles.md §11): the one the opener asked for, else the player's pick,
  // until an icon picks another. Project+'s profile carries the picked game's standing; any other game's is fetched.
  const [picked, setPicked] = useState<string | null>(null);
  const selected = picked ?? game ?? data?.primaryGame ?? "";
  const ownStanding =
    data == null
      ? undefined
      : selected === ""
      ? data.ranked
      : selected === data.primaryGame
      ? data.primaryRanked
      : undefined;
  const gameQuery = useQuery({
    queryKey: ["profile", uid, selected],
    queryFn: () => backendService.fetchProfile(uid, selected),
    enabled: data != null && ownStanding == null,
    placeholderData: keepPreviousData,
  });
  const shownRanked = ownStanding ?? gameQuery.data?.ranked ?? data?.ranked;
  const games = useMemo(
    () => ({
      selected,
      onPick: setPicked,
      loading: ownStanding == null && (gameQuery.isPending || gameQuery.isPlaceholderData),
    }),
    [selected, ownStanding, gameQuery.isPending, gameQuery.isPlaceholderData],
  );
  const pencilFound = useOwnProfileHint((s) => s.opened);
  const markPencilFound = useOwnProfileHint((s) => s.markOpened);
  const stream = useTwitchStream(uid);
  // A typed Twitch handle that was never connected: the pencil glows again, then Connect account in edit mode; the
  // pencil's click ends the hint on this client, connected or not (lib/twitch/use_twitch.ts).
  const twitchHint = useTwitchHint() && own;
  const markTwitchHintDone = useTwitchHintDone((s) => s.markDone);
  const [connectGlow, setConnectGlow] = useState(false);
  const ownEditing = useMemo(() => ({ ...editing, twitchGlow: connectGlow }), [editing, connectGlow]);
  return (
    <div className={styles.dialog}>
      <ProfileCorner
        onClose={onClose}
        edit={
          own && data ? (
            editMode ? (
              <Tooltip title={Messages.doneEditing()}>
                <IconButton
                  size="small"
                  aria-label={Messages.doneEditing()}
                  aria-pressed={true}
                  className={styles.editOn}
                  onClick={() => setEditMode(false)}
                  data-testid="profile-edit"
                >
                  <CheckIcon fontSize="small" />
                </IconButton>
              </Tooltip>
            ) : (
              <EditPencil
                glow={!pencilFound || twitchHint}
                onClick={() => {
                  setEditMode(true);
                  if (!pencilFound) {
                    markPencilFound();
                  }
                  if (twitchHint) {
                    markTwitchHintDone();
                    setConnectGlow(true);
                  }
                }}
              />
            )
          ) : undefined
        }
      />
      {data ? (
        <ProfileView
          profile={shownRanked === data.ranked ? data : { ...data, ranked: shownRanked ?? data.ranked }}
          games={games}
          actions={
            own ? (
              // Switch account and Log out on the left of the link, one row (Sarah's board).
              <OwnAccountActions ruled={false} onClose={onClose} />
            ) : (
              <ProfileActions profile={data} onDone={onClose} />
            )
          }
          nameExtra={<ProfileFriendPill profile={data} />}
          editing={own && editMode ? ownEditing : null}
          stream={stream}
          onCopyLink={(link) => void navigator.clipboard.writeText(link).then(() => showSuccess(Messages.linkCopied()))}
          onCopyText={(text) =>
            void navigator.clipboard.writeText(text).then(() => showSuccess(Messages.discordCopied(text)))
          }
        />
      ) : isLoading ? (
        <div className={styles.status}>
          {seedName && <div className={styles.name}>{seedName}</div>}
          <CircularProgress size={24} />
        </div>
      ) : (
        <div className={styles.status}>
          {seedName && <div className={styles.name}>{seedName}</div>}
          <div>{error ? Messages.couldNotLoad() : Messages.notFound()}</div>
        </div>
      )}
      {/* Without the profile (it couldn't load) the account links still show, under the message. */}
      {own && !data && !isLoading && <OwnAccountActions ruled={true} onClose={onClose} />}
    </div>
  );
};

/** Top right: on the player's own profile the pencil (the check in edit mode), then the X. */
export const ProfileCorner = ({ edit, onClose }: { edit?: React.ReactNode; onClose?: () => void }) => (
  <div className={styles.corner}>
    {edit}
    {onClose && (
      <IconButton size="small" aria-label={Messages.close()} onClick={onClose}>
        <CloseIcon fontSize="small" />
      </IconButton>
    )}
  </div>
);

/** The pencil beside the X on the player's own profile that opens edit mode; it glows gold until clicked once. */
export const EditPencil = ({ glow, onClick }: { glow: boolean; onClick: () => void }) => (
  <Tooltip title={Messages.editProfile()}>
    <IconButton
      size="small"
      aria-label={Messages.editProfile()}
      aria-pressed={false}
      className={clsx(glow && styles.pencilGlow)}
      onClick={onClick}
      data-testid="profile-edit"
    >
      <EditOutlinedIcon fontSize="small" />
    </IconButton>
  </Tooltip>
);

/** The player's own profile's account actions; each closes the profile and opens its dialog (user_menu.tsx). */
const OwnAccountActions = ({ ruled, onClose }: { ruled: boolean; onClose: () => void }) => {
  const show = useAccountDialogs((s) => s.show);
  const activated = useAccount((s) => s.userData?.playKey != null);
  const emailVerified = useAccount((s) => s.user?.emailVerified ?? true);
  const serverError = useAccount((s) => s.serverError);
  return (
    <OwnAccountButtons
      activate={!activated && !serverError}
      verify={!emailVerified}
      ruled={ruled}
      onOpen={(dialog) => {
        onClose();
        show(dialog);
      }}
    />
  );
};

/**
 * Under the player's own profile: Switch account and Log out on the right, below the web link, and above them
 * Activate online play / Verify email until they're done (also the stories'). `ruled`: no web link above, so a rule.
 */
export const OwnAccountButtons = ({
  activate,
  verify,
  ruled = false,
  onOpen,
}: {
  activate: boolean;
  verify: boolean;
  ruled?: boolean;
  onOpen: (dialog: AccountDialog) => void;
}) => (
  <div className={clsx(styles.account, ruled && styles.ruled)} data-testid="profile-account">
    {(activate || verify) && (
      <div className={styles.todo}>
        {activate && (
          <Button variant="contained" size="small" onClick={() => onOpen("activate")}>
            {Messages.activateOnlinePlay()}
          </Button>
        )}
        {verify && (
          <Button variant="contained" size="small" onClick={() => onOpen("verify")}>
            {Messages.verifyEmail()}
          </Button>
        )}
      </div>
    )}
    <Button size="small" className={styles.accountLink} onClick={() => onOpen("switch")}>
      {Messages.switchAccount()}
    </Button>
    <Button size="small" className={styles.accountLink} onClick={() => onOpen("logout")}>
      {Messages.logOut()}
    </Button>
  </div>
);

/**
 * Edit mode's server calls for the player's own profile: the name through the display-name rename path (the slur filter
 * applies; the header's name follows), the rest through `PUT /v1/me/profile`. The profile shown takes the answer; a
 * refusal is a toast with the server's message.
 */
function useProfileEditing(uid: string): ProfileEditing {
  const { backendService } = useServices();
  const { showError } = useToasts();
  const queryClient = useQueryClient();
  const setDisplayName = useAccount((s) => s.setDisplayName);
  return useMemo(
    () => ({
      rename: async (name: string) => {
        try {
          await backendService.changeDisplayName(name);
          setDisplayName(name);
        } catch (err) {
          showError(err);
          throw err;
        } finally {
          await queryClient.invalidateQueries({ queryKey: ["profile", uid] });
        }
      },
      save: async (update: ProfileUpdate) => {
        try {
          const profile = await backendService.updateProfile(update);
          queryClient.setQueryData(["profile", uid], profile);
        } catch (err) {
          showError(err);
          throw err;
        }
      },
    }),
    [backendService, queryClient, setDisplayName, showError, uid],
  );
}

/** The friend button beside someone else's name, when the chat is there (logged in, online play set up). */
const ProfileFriendPill = ({ profile }: { profile: PlayerProfile }) => {
  const myUid = useAccount((s) => s.user?.uid);
  const canChat = useAccount((s) => s.userData?.playKey != null);
  if (!myUid || !canChat || myUid === profile.uid || !profile.connectCode) {
    return null;
  }
  return (
    <FriendPill
      player={{ uid: profile.uid, displayName: profile.displayName, connectCode: profile.connectCode }}
      long={true}
    />
  );
};

/** Message and Ignore user, for someone else's profile when the chat is there (logged in, online play set up). */
const ProfileActions = ({ profile, onDone }: { profile: PlayerProfile; onDone: () => void }) => {
  const myUid = useAccount((s) => s.user?.uid);
  const canChat = useAccount((s) => s.userData?.playKey != null);
  const ignored = useSocial((s) => s.state.ignored.includes(profile.uid));
  const online = useSocial((s) => s.state.online.some((p) => p.uid === profile.uid));
  const room = useSocial((s) => s.state.room);
  const modsRoom = useSocial((s) => modsRoomInvite(s.state));
  const waiting = useSocial((s) => waitsForRoom(s.pendingRoom, s.state.room));
  const { message, setIgnored, invite } = useSocialActions();
  if (!myUid || !canChat || myUid === profile.uid) {
    return null;
  }
  const player = { uid: profile.uid, displayName: profile.displayName, connectCode: profile.connectCode };
  return (
    <ProfileButtons
      onInvite={online && (waiting || inviteBlocked(room, modsRoom) == null) ? () => void invite(player) : undefined}
      ignored={ignored}
      onMessage={() => {
        message(player);
        onDone();
      }}
      onIgnore={() => void setIgnored(player, !ignored)}
    />
  );
};

/**
 * The buttons themselves (also the stories'): Invite to game and Message a pair of main buttons, and Ignore user quiet
 * and grey on the web link's row, as the player's own Switch account and Log out. The icons are the right-click menu's.
 */
export const ProfileButtons = ({
  ignored,
  onMessage,
  onIgnore,
  onInvite,
}: {
  ignored: boolean;
  onMessage: () => void;
  onIgnore: () => void;
  /** Invite to game: the player is online and the invite can go (the right-click menu's rule). */
  onInvite?: () => void;
}) => (
  <>
    <div className={styles.peerButtons}>
      {onInvite && (
        <Button
          variant="contained"
          size="small"
          startIcon={<MailOutlineRoundedIcon />}
          onClick={onInvite}
          data-testid="profile-invite"
        >
          {SocialMessages.inviteToGame()}
        </Button>
      )}
      <Button variant="contained" size="small" startIcon={<ChatBubbleOutlineRoundedIcon />} onClick={onMessage}>
        {Messages.message()}
      </Button>
    </div>
    <Button
      size="small"
      className={styles.accountLink}
      startIcon={<BlockRoundedIcon sx={{ fontSize: "15px !important" }} />}
      onClick={onIgnore}
    >
      {ignored ? Messages.unignoreUser() : Messages.ignoreUser()}
    </Button>
  </>
);
