// Home > Other Games' Brawlback section (mods_view.tsx), under our own public rooms: Brawlback's rooms (its
// "lobbies": any game its Dolphin plays, 2 to 4 players, an optional password), listed in our rooms' rows
// (docs/design/brawlback-crossplay.md). Without an account: Connect account. During the set-up: what runs, on one
// line; when something stopped it, why, and Set up (the way to Settings > Add-ons, where it is put right). When
// Brawlback's Dolphin no longer takes this launcher's tickets ("outdated"): that Dolphin's own reason. In a room:
// that room on top with its members, until its host starts the game (then it is a match, in the sidebar's box).
// A pure view of BrawlbackState.
import type { BrawlbackJob, BrawlbackJoinedRoom, BrawlbackRoom, BrawlbackState } from "@dolphin/brawlback/types";
import { BRAWLBACK_NAME } from "@dolphin/brawlback/types";
import ChevronRightIcon from "@mui/icons-material/ChevronRight";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import LockOutlinedIcon from "@mui/icons-material/LockOutlined";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import LinearProgress from "@mui/material/LinearProgress";
import TextField from "@mui/material/TextField";
import { clsx } from "clsx";
import { useEffect, useState } from "react";

import { BrawlbackMark } from "@/components/brawlback/brawlback_mark";
import { LoginFormMessages } from "@/components/login_form/login_form.messages";
import { RowTooltip } from "@/components/row_tooltip";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import {
  brawlbackJobPercent,
  brawlbackOtherRooms,
  brawlbackRoomJoin,
  brawlbackRoomsLook,
} from "@/lib/brawlback/use_brawlback";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { BrawlbackMessages } from "@/pages/settings/addons_settings/brawlback.messages";
import { brawlbackJobLine } from "@/pages/settings/addons_settings/brawlback_setting_view";
import { GameSettingsMessages } from "@/pages/settings/game_settings/game_settings.messages";

import own from "./brawlback_rooms.module.css";
import { ModsMessages as Messages } from "./mods.messages";
import styles from "./mods.module.css";

export type BrawlbackRoomsViewProps = {
  /** null: not read yet (or no main: Storybook, the mocked dev page); no section. */
  state: BrawlbackState | null;
  /** The room being joined: asked, and main has not answered (its game's download comes first, in `state.job`). */
  joiningId?: string | null;
  /** Connect account was clicked and main has not answered. */
  busy?: boolean;
  onConnect: () => void;
  onCancelConnect: () => void;
  /** Settings > Add-ons, where the set-up is. */
  onSetUp: () => void;
  onJoin: (room: BrawlbackRoom, password?: string) => void;
  onLeave: () => void;
  onCancelJob: () => void;
  /** Opens with the password asked for this room (stories). */
  initialPasswordFor?: BrawlbackRoom | null;
};

const JobBar = ({ job }: { job: BrawlbackJob }) => (
  <div className={styles.progress} data-testid="brawlback-rooms-job">
    <LinearProgress
      variant={job.total > 0 ? "determinate" : "indeterminate"}
      value={brawlbackJobPercent(job)}
      style={{ borderRadius: 2 }}
    />
    <span className={own.jobText}>{brawlbackJobLine(job)}</span>
  </div>
);

const Players = ({ room }: { room: BrawlbackRoom }) => (
  <span className={styles.roomPlayers}>
    <PersonOutlineIcon style={{ fontSize: 16 }} />
    {Messages.roomPlayers(room.players, room.maxPlayers)}
  </span>
);

const RoomName = ({ room }: { room: BrawlbackRoom }) => (
  <div className={clsx(styles.roomHost, own.name)}>
    {room.locked && <LockOutlinedIcon className={own.lock} data-testid="brawlback-room-locked" />}
    <span>{room.name}</span>
  </div>
);

/** What stopped the set-up, when nothing runs: the reason the Add-ons card gives. */
const stoppedReason = (state: BrawlbackState): { text: string; error: boolean } | null => {
  if (state.job) {
    return null;
  }
  if (state.error) {
    return { text: state.error, error: true };
  }
  if (state.status === "needsDisc" && state.disc.status === "none") {
    return { text: AddonsSettingsMessages.statusText("needsDisc"), error: false };
  }
  if (state.status === "discUnlisted") {
    return { text: BrawlbackMessages.discUnlisted(), error: false };
  }
  return null;
};

/**
 * The room the player is in, or is joining: its name, players and game, the members (the host's crown, "you"), that
 * it waits for its host and Leave; while its game's files download, their progress and Cancel instead.
 */
const TopRoom = ({
  room,
  joined,
  job,
  onLeave,
  onCancelJob,
}: {
  /** null: a game's download whose room is not known here (the page was opened during it). */
  room: BrawlbackRoom | null;
  joined: BrawlbackJoinedRoom | null;
  /** The game's download, if one runs. */
  job: BrawlbackJob | null;
  onLeave: () => void;
  onCancelJob: () => void;
}) => (
  <div
    className={own.top}
    data-testid="brawlback-room"
    data-room={room?.id}
    data-state={joined ? "in" : job ? "downloading" : "joining"}
  >
    {room && (
      <>
        {/* The name has the line, with Leave; under it the game, the players and that it waits. */}
        <div className={own.topHead}>
          <RoomName room={room} />
          {joined && (
            <Button size="small" variant="outlined" color="inherit" className={own.button} onClick={onLeave}>
              {Messages.leave()}
            </Button>
          )}
        </div>
        <div className={own.topSub}>
          <span className={own.topGame}>{room.gameName}</span>
          <Players room={room} />
          {joined && !job && (
            <span className={own.waiting} data-testid="brawlback-room-waiting">
              {PublicRoomsMessages.statusWaiting()}
            </span>
          )}
        </div>
      </>
    )}
    {joined && joined.members.length > 0 && (
      <div className={own.members} data-testid="brawlback-room-members">
        {joined.members.map((member) => (
          <span key={member.id} className={clsx(own.member, member.me && own.me)} data-me={member.me || undefined}>
            {member.host && (
              <span className={styles.crown} title={Messages.hostLabel()}>
                ♛
              </span>
            )}
            <span className={own.memberName}>{member.name}</span>
            {member.me && <span className={styles.badge}>{Messages.you()}</span>}
          </span>
        ))}
      </div>
    )}
    {job ? (
      <div className={own.download}>
        <JobBar job={job} />
        <Button size="small" variant="outlined" color="inherit" className={own.button} onClick={onCancelJob}>
          {Messages.cancel()}
        </Button>
      </div>
    ) : (
      !joined && <LinearProgress style={{ borderRadius: 2, marginTop: 8 }} />
    )}
  </div>
);

/** A locked room's password, asked before the join: the account pages' Password field. */
export const BrawlbackPasswordDialog = ({
  room,
  onClose,
  onJoin,
}: {
  /** null: closed. */
  room: BrawlbackRoom | null;
  onClose: () => void;
  onJoin: (password: string) => void;
}) => {
  const [password, setPassword] = useState("");
  // The room last asked for: its name stays in the title while the dialog closes.
  const [shown, setShown] = useState(room);
  useEffect(() => {
    if (room) {
      setShown(room);
      setPassword("");
    }
  }, [room]);
  const join = () => {
    if (password) {
      onJoin(password);
    }
  };
  return (
    <Dialog open={room !== null} onClose={onClose} maxWidth="xs" fullWidth={true}>
      <DialogTitle className={own.dialogTitle}>{shown?.name}</DialogTitle>
      <DialogContent>
        <div className={own.dialogGame}>{shown?.gameName}</div>
        <TextField
          type="password"
          label={LoginFormMessages.password()}
          value={password}
          autoFocus={true}
          fullWidth={true}
          size="small"
          inputProps={{ spellCheck: false, autoComplete: "off", "data-testid": "brawlback-room-password" }}
          onChange={(e) => setPassword(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              join();
            }
          }}
        />
      </DialogContent>
      <DialogActions>
        <Button onClick={onClose}>{Messages.cancel()}</Button>
        <Button variant="contained" disabled={!password} onClick={join} data-testid="brawlback-room-password-join">
          {Messages.join()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};

export const BrawlbackRoomsView = ({
  state,
  joiningId = null,
  busy,
  onConnect,
  onCancelConnect,
  onSetUp,
  onJoin,
  onLeave,
  onCancelJob,
  initialPasswordFor = null,
}: BrawlbackRoomsViewProps) => {
  const [asking, setAsking] = useState<BrawlbackRoom | null>(initialPasswordFor);
  const look = brawlbackRoomsLook(state);
  if (!state || look === "hidden") {
    return null;
  }
  const heading = (
    <h2 className={clsx(styles.heading, own.heading)}>
      <BrawlbackMark size={17} />
      {BRAWLBACK_NAME}
    </h2>
  );
  if (look === "signedOut") {
    const signingIn = state.status === "signingIn";
    return (
      <section className={clsx(styles.section, own.section)} data-testid="brawlback-rooms" data-look={look}>
        <div className={clsx(styles.bar, own.barOnly)}>
          {heading}
          {signingIn && (
            <Button size="small" color="inherit" className={own.button} onClick={onCancelConnect}>
              {Messages.cancel()}
            </Button>
          )}
          <Button
            size="small"
            variant="outlined"
            color="inherit"
            className={own.button}
            startIcon={signingIn ? <CircularProgress size={12} color="inherit" /> : undefined}
            disabled={busy || signingIn}
            onClick={onConnect}
            data-testid="brawlback-rooms-connect"
          >
            {TwitchMessages.connectAccount()}
          </Button>
        </div>
      </section>
    );
  }

  const gameJob = state.job?.kind === "game" ? state.job : null;
  const joined = state.room;
  const joining = !joined && joiningId != null ? (state.rooms ?? []).find((r) => r.id === joiningId) ?? null : null;
  const top = joined != null || joining != null || gameJob != null;
  // One room at a time, and none while a match of Brawlback's is on.
  const taken = top || joiningId != null || state.match != null;
  const others = brawlbackOtherRooms(state).filter((room) => room.id !== joining?.id);
  const reason = look === "setUp" ? stoppedReason(state) : null;
  // The set-up: what runs, or what stopped it. Cancelled, it is Set up alone, beside the title.
  const settingUp = look === "setUp" && (state.job != null || reason != null);
  const bare = look === "setUp" && !settingUp && !top && others.length === 0;
  return (
    <section className={clsx(styles.section, own.section)} data-testid="brawlback-rooms" data-look={look}>
      <div className={clsx(styles.bar, bare && own.barOnly)}>
        {heading}
        {/* Only when the set-up waits for the player: while it runs there is nothing to do. */}
        {look === "setUp" && !state.job && (
          <Button
            size="small"
            variant="outlined"
            color="inherit"
            className={own.button}
            onClick={onSetUp}
            data-testid="brawlback-rooms-set-up"
          >
            {GameSettingsMessages.emissarySetUp()}
          </Button>
        )}
      </div>
      {!bare && (
        <div className={styles.room}>
          {settingUp && (
            <div className={own.setUp} data-testid="brawlback-rooms-setting-up">
              {state.job && <JobBar job={state.job} />}
              {reason && <div className={clsx(own.reason, reason.error && own.reasonError)}>{reason.text}</div>}
            </div>
          )}
          {look === "outdated" && state.error && (
            <div className={own.setUp} data-testid="brawlback-rooms-outdated">
              <div className={own.reason}>{state.error}</div>
            </div>
          )}
          {top && (
            <TopRoom
              room={joined ?? joining}
              joined={joined}
              job={gameJob}
              onLeave={onLeave}
              onCancelJob={onCancelJob}
            />
          )}
          {look === "loading" && !top && <p className={styles.empty}>{Messages.publicRoomsLoading()}</p>}
          {look === "empty" && !top && <p className={styles.empty}>{PublicRoomsMessages.noRooms()}</p>}
          {others.length > 0 && (
            <ul className={styles.roomList}>
              {others.map((room) => {
                const join = brawlbackRoomJoin(room);
                const can = join === "join" || join === "download";
                const off = taken || !can;
                return (
                  <li key={room.id}>
                    <RowTooltip
                      title={
                        join === "full"
                          ? PublicRoomsMessages.fullTooltip()
                          : can && !taken
                          ? PublicRoomsMessages.joinTooltip()
                          : ""
                      }
                      placement="top"
                      enterDelay={600}
                      disableInteractive={true}
                    >
                      <button
                        type="button"
                        className={clsx(styles.roomRow, join === "no" && styles.roomRowOff)}
                        aria-disabled={off}
                        data-room={room.id}
                        data-join={join}
                        onClick={() => {
                          if (off) {
                            return;
                          }
                          if (room.locked) {
                            setAsking(room);
                          } else {
                            onJoin(room);
                          }
                        }}
                      >
                        <div className={styles.roomTop}>
                          <RoomName room={room} />
                          <Players room={room} />
                          <span className={clsx(styles.roomAction, off && join !== "full" && own.actionOff)}>
                            {join === "full" ? (
                              PublicRoomsMessages.full()
                            ) : (
                              <>
                                {join === "download" && (
                                  <DownloadRoundedIcon style={{ fontSize: 16 }} data-testid="brawlback-room-download" />
                                )}
                                {Messages.join()}
                                <ChevronRightIcon style={{ fontSize: 18 }} />
                              </>
                            )}
                          </span>
                        </div>
                        <div className={styles.roomGame}>{room.gameName}</div>
                      </button>
                    </RowTooltip>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
      <BrawlbackPasswordDialog
        room={asking}
        onClose={() => setAsking(null)}
        onJoin={(password) => {
          const room = asking;
          setAsking(null);
          if (room) {
            onJoin(room, password);
          }
        }}
      />
    </section>
  );
};
