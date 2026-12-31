import type { RoomVisibility } from "@dolphin/hand_off_target";
import { ROOM_VISIBILITIES } from "@dolphin/hand_off_target";
import AddRoundedIcon from "@mui/icons-material/AddRounded";
import ChevronRightIcon from "@mui/icons-material/ChevronRight";
import CloudOffOutlinedIcon from "@mui/icons-material/CloudOffOutlined";
import LockOutlinedIcon from "@mui/icons-material/LockOutlined";
import MeetingRoomOutlinedIcon from "@mui/icons-material/MeetingRoomOutlined";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useState } from "react";

import { ShellMessages } from "@/app/shell/shell.messages";
import { CharacterIcon, useHasStockIcons } from "@/components/profile/character_icon";
import { RoomNameMessages } from "@/components/room_name/room_name.messages";
import { RoomNameField } from "@/components/room_name/room_name_field";
import { RowTooltip } from "@/components/row_tooltip";
import { FriendsIcon } from "@/components/social/friend_icons";
import { SocialMessages } from "@/components/social/social.messages";
import { SplitButton } from "@/components/split_button/split_button";
import { UserName } from "@/components/user_name/user_name";
import { useListMotion } from "@/lib/motion/use_list_motion";
import type { GamePickItem } from "@/pages/play/game_pick_menu";
import { GamePickMenu } from "@/pages/play/game_pick_menu";
import type { PublicRoom, RoomMode, YourRoom } from "@/services/backend/types";

import { JoinCodeBox } from "./join_code_box";
import { PublicRoomsMessages as Messages } from "./public_rooms.messages";
import styles from "./public_rooms.module.css";
import { roomCustomRuleset } from "./room_ruleset";
import { VisibilityIcon, visibilityLabel, VisibilityMenu } from "./visibility_menu";

/** What the block shows. */
export type PublicRoomsState =
  | { kind: "logged-out" }
  | { kind: "loading" }
  | { kind: "unreachable" }
  | {
      kind: "ready";
      online: number;
      rooms: PublicRoom[];
      /**
       * Home: the rooms of the games not ticked, listed below the ticked games' under a separator (no separator when
       * the ticked games have none).
       */
      others?: PublicRoom[];
    };

export type PublicRoomsViewProps = {
  state: PublicRoomsState;
  /** The room whose join is in progress (its row shows a spinner, the others wait). */
  joiningCode?: string;
  onJoin: (room: PublicRoom) => void;
  /** A code typed in the room code box (any room, private ones too); resolves to whether the game took it. */
  onJoinCode?: (code: string) => Promise<boolean> | void;
  /** The box's join is being handed to the game (`joiningCode` is its code). */
  joiningByCode?: boolean;
  onRetry: () => void;
  onLogIn: () => void;
  /** Home's "Create room": the game creates a room of this kind, as WITH FRIENDS > Create Room does. */
  onCreate?: (visibility: RoomVisibility) => void;
  /** The kind Create room itself opens, and the ones its menu offers (visibility_menu.tsx). */
  visibility?: RoomVisibility;
  visibilities?: readonly RoomVisibility[];
  /** A box of that menu: the kind Create room opens from now on. */
  onVisibility?: (visibility: RoomVisibility) => void;
  /** A create is being handed to the game. */
  creating?: boolean;
  /** The picture of the game Create room opens, in place of its + (Home's game chips). */
  createArt?: React.ReactNode;
  /**
   * Several games to make a room in (Home with several ticked): the picture on Create room is its own part, with an
   * arrow, and opens their menu (each with the rules its room starts with); picking one only picks.
   */
  createPick?: { items: readonly GamePickItem[]; picked: string; onPick: (key: string) => void };
  /** Shown left of Create room: the ruleset box (ruleset_box.tsx). */
  rulesetBox?: React.ReactNode;
  /** The player has never created a room from here: "Create room" glows until they do. */
  highlightCreate?: boolean;
  /** A click on a room's ruleset name: shows the ruleset. */
  onShowRuleset?: (room: PublicRoom) => void;
  /** Stories and screenshots: show this row as hovered or pressed. */
  forceRowState?: { code: string; state: "hover" | "pressed" };
  /** The P+ room the player is in: listed first, marked, and named by its host. */
  yourRoom?: YourRoom | null;
  /** The host names their room (empty: no name); throws when the server refused it. */
  onRenameRoom?: (code: string, name: string) => Promise<void>;
  /** An admin account: every room has the pencil, and names it as its host would. */
  onAdminRenameRoom?: (code: string, name: string) => Promise<void>;
  /** Stories and screenshots: your room's name box open with this text. */
  forceEditText?: string;
  /** A room's game as a picture before its name (Home: every room, every-game.md). */
  roomArt?: (room: PublicRoom) => React.ReactNode;
};

/**
 * Home > Overview's room list: players online and the public rooms (docs/design/rooms.md §1.1). The header holds only
 * the title and the players in game; the row under it joins a room by its code (left) and creates one with the
 * ruleset box (right).
 * A full room is shown but cannot be clicked; a room in game can be clicked while an open slot is
 * empty (the player waits in the room until the game ends).
 */
export const PublicRoomsView = ({
  state,
  joiningCode,
  onJoin,
  onJoinCode,
  joiningByCode = false,
  onRetry,
  onLogIn,
  onCreate,
  visibility = "public",
  visibilities = ROOM_VISIBILITIES,
  onVisibility,
  creating = false,
  createArt,
  createPick,
  rulesetBox,
  highlightCreate = false,
  onShowRuleset,
  forceRowState,
  yourRoom,
  onRenameRoom,
  onAdminRenameRoom,
  forceEditText,
  roomArt,
}: PublicRoomsViewProps) => {
  const [pickAnchor, setPickAnchor] = useState<HTMLElement | null>(null);
  const [kindAnchor, setKindAnchor] = useState<HTMLElement | null>(null);
  const createBusy = creating || joiningCode != null;
  const kindMenu = {
    label: visibilityLabel(visibility),
    content: <VisibilityIcon visibility={visibility} />,
    onMenu: setKindAnchor,
    open: kindAnchor !== null,
    disabled: createBusy,
    testId: "create-room-kind",
  };
  const listRef = useListMotion<HTMLUListElement>();
  return (
    <section className={styles.block}>
      <div className={styles.bar}>
        <h2 className={styles.heading}>{Messages.publicRooms()}</h2>
        {state.kind !== "logged-out" && (onJoinCode || onCreate) && (
          <div className={styles.toolbar}>
            {onJoinCode && (
              <JoinCodeBox
                onJoin={onJoinCode}
                joining={joiningByCode}
                disabled={creating || (joiningCode != null && !joiningByCode)}
              />
            )}
            {onCreate && (
              <>
                {rulesetBox}
                <Tooltip
                  title={Messages.createRoomTooltip()}
                  placement="top"
                  enterDelay={400}
                  disableInteractive={true}
                >
                  <span className={styles.createRoom}>
                    {createPick ? (
                      <SplitButton
                        variant="outlined"
                        menuSide="start"
                        menuContent={creating ? <CircularProgress color="inherit" size={14} /> : createArt}
                        label={Messages.createRoom()}
                        onClick={() => onCreate(visibility)}
                        disabled={createBusy}
                        menuDisabled={createBusy}
                        menuLabel={ShellMessages.otherGames()}
                        onMenu={setPickAnchor}
                        menuOpen={pickAnchor !== null}
                        endMenu={kindMenu}
                        className={clsx(styles.createButton, highlightCreate && !creating && styles.createHighlight)}
                        testId="create-room"
                        menuTestId="create-room-pick"
                      />
                    ) : (
                      <SplitButton
                        variant="outlined"
                        startIcon={
                          creating ? <CircularProgress color="inherit" size={14} /> : createArt ?? <AddRoundedIcon />
                        }
                        label={Messages.createRoom()}
                        onClick={() => onCreate(visibility)}
                        disabled={createBusy}
                        menuContent={kindMenu.content}
                        menuLabel={kindMenu.label}
                        onMenu={kindMenu.onMenu}
                        menuDisabled={kindMenu.disabled}
                        menuOpen={kindMenu.open}
                        menuTestId={kindMenu.testId}
                        className={clsx(styles.createButton, highlightCreate && !creating && styles.createHighlight)}
                        testId="create-room"
                      />
                    )}
                  </span>
                </Tooltip>
                <VisibilityMenu
                  anchor={kindAnchor}
                  kinds={visibilities}
                  ticked={visibility}
                  onOpenRoom={onCreate}
                  onTick={(v) => onVisibility?.(v)}
                  onClose={() => setKindAnchor(null)}
                />
                {createPick && (
                  <GamePickMenu
                    anchor={pickAnchor}
                    items={createPick.items}
                    picked={createPick.picked}
                    onPick={createPick.onPick}
                    onClose={() => setPickAnchor(null)}
                    testId="create-room-menu"
                  />
                )}
              </>
            )}
          </div>
        )}
      </div>
      <div className={styles.body}>{renderBody()}</div>
    </section>
  );

  function renderBody() {
    switch (state.kind) {
      case "logged-out":
        return (
          <div className={styles.centered}>
            <LockOutlinedIcon style={{ fontSize: 48 }} />
            <p>{Messages.loggedOut()}</p>
            <Button color="secondary" variant="outlined" onClick={onLogIn}>
              {Messages.logIn()}
            </Button>
          </div>
        );
      case "loading":
        return (
          <div className={styles.centered}>
            <CircularProgress color="inherit" />
          </div>
        );
      case "unreachable":
        return (
          <div className={styles.centered}>
            <CloudOffOutlinedIcon style={{ fontSize: 48 }} />
            <p>{Messages.unreachable()}</p>
            <Button color="secondary" onClick={onRetry}>
              {Messages.retry()}
            </Button>
          </div>
        );
      case "ready": {
        const others = state.others ?? [];
        if (state.rooms.length === 0 && others.length === 0) {
          return (
            <div className={styles.centered}>
              <MeetingRoomOutlinedIcon style={{ fontSize: 48 }} />
              <div>
                <p>{Messages.noRooms()}</p>
                {onCreate ? (
                  <p>{Messages.createAbove()}</p>
                ) : (
                  <p>
                    {Messages.createInGame()} <span className={styles.menuPath}>{Messages.createInGamePath()}</span>
                  </p>
                )}
              </div>
            </div>
          );
        }
        // The player's own room is first even when it is another game's.
        const own = others.find((r) => r.code === yourRoom?.code);
        const top = pinOwn(own ? [own, ...state.rooms] : state.rooms, yourRoom?.code);
        const below = own ? others.filter((r) => r !== own) : others;
        return (
          <ul ref={listRef} className={styles.list}>
            {top.map(renderRoom)}
            {top.length > 0 && below.length > 0 && (
              <li className={styles.separator} role="separator" data-testid="other-games-rooms" />
            )}
            {below.map(renderRoom)}
          </ul>
        );
      }
    }
  }

  function renderRoom(room: PublicRoom) {
    return room.code === yourRoom?.code ? (
      <li key={room.code}>
        <OwnRoomRow
          room={room}
          art={roomArt?.(room)}
          host={yourRoom.host || onAdminRenameRoom != null}
          onRename={yourRoom.host ? onRenameRoom : onAdminRenameRoom}
          onShowRuleset={onShowRuleset}
          forceEditText={forceEditText}
        />
      </li>
    ) : (
      <li key={room.code}>
        <RoomRow
          room={room}
          art={roomArt?.(room)}
          joining={joiningCode === room.code}
          busy={joiningCode != null}
          onJoin={onJoin}
          onShowRuleset={onShowRuleset}
          onRename={onAdminRenameRoom}
          forceState={forceRowState?.code === room.code ? forceRowState.state : undefined}
        />
      </li>
    );
  }
};

const modeLabel = (mode: RoomMode): string => {
  switch (mode) {
    case "1v1":
      return Messages.modeOneVsOne();
    case "ffa":
      return Messages.modeFfa();
    case "teams":
      return Messages.modeTeams();
  }
};

/** The player's own room first, the others in the server's order. */
const pinOwn = (rooms: PublicRoom[], own: string | undefined): PublicRoom[] => {
  const mine = rooms.find((r) => r.code === own);
  return mine ? [mine, ...rooms.filter((r) => r !== mine)] : rooms;
};

/** The room's players, the host's name with a crown, each with their flag when they show one (hover: their profile). */
const PlayerNames = ({ room }: { room: PublicRoom }) => {
  const hostAt = room.names.indexOf(room.host);
  return (
    <div className={styles.names}>
      {room.names.map((n, i) => (
        <React.Fragment key={i}>
          {i > 0 && " · "}
          {i === hostAt && (
            <span className={styles.crown} title={Messages.hostTooltip()}>
              {"♛ "}
            </span>
          )}
          <UserName
            user={{
              uid: room.uids?.[i],
              displayName: n,
              country: room.countries?.[i],
              badges: room.badges?.[i],
              wii: room.wii?.[i],
            }}
            showCode={false}
            showFlag={true}
            badgePlace="rooms"
            className={styles.playerName}
          />
        </React.Fragment>
      ))}
    </div>
  );
};

/**
 * The players' mains (when they show them, and with the disc; an admin's custom main icon in place of one,
 * docs/design/profiles.md §10) and how full the room is.
 */
const RoomPlayers = ({ room }: { room: PublicRoom }) => {
  const hasStocks = useHasStockIcons();
  const mains = hasStocks
    ? room.names
        .map((_, i) => ({
          main: room.mains?.[i] ?? null,
          icon: room.mainIcons?.[i] ?? null,
          label: room.mainIconLabels?.[i] ?? null,
        }))
        .filter((m) => m.main || m.icon)
    : [];
  return (
    <span className={styles.players}>
      {mains.length > 0 ? (
        <span className={styles.mains}>
          {mains.map((m, i) => (
            <CharacterIcon key={i} character={m.main ?? ""} icon={m.icon} iconLabel={m.label} size={20} />
          ))}
        </span>
      ) : (
        <PersonOutlineIcon style={{ fontSize: 16 }} />
      )}
      {Messages.playersInRoom(room.players, room.openSlots)}
    </span>
  );
};

/** A friends-only room (docs/design/friends.md): the friends icon before its name, in the accent. */
const FriendsOnlyMark = ({ room }: { room: PublicRoom }) =>
  room.friends ? (
    <RowTooltip title={SocialMessages.friendsOnlyRoom()} placement="top" disableInteractive={true}>
      <span className={styles.friendsOnly} data-testid={`friends-only-${room.code}`}>
        <FriendsIcon style={{ fontSize: 16 }} />
      </span>
    </RowTooltip>
  ) : null;

/** The player's own room: not a button (they are in it), marked, and its host's pencil names it. */
const OwnRoomRow = ({
  room,
  art,
  host,
  onRename,
  onShowRuleset,
  forceEditText,
}: {
  room: PublicRoom;
  /** The room's game, before its name, as on the other rooms. */
  art?: React.ReactNode;
  host: boolean;
  onRename?: (code: string, name: string) => Promise<void>;
  onShowRuleset?: (room: PublicRoom) => void;
  forceEditText?: string;
}) => {
  const inGame = room.status === "in-game";
  return (
    <div className={clsx(styles.row, styles.own)} data-room={room.code} data-own-room="true">
      <RoomMainCell art={art}>
        <div className={styles.hostLine}>
          <FriendsOnlyMark room={room} />
          <div className={styles.host}>
            <RoomNameField
              name={room.name ?? null}
              fallback={RoomNameMessages.defaultName(room.host)}
              canEdit={host && !!onRename}
              onSave={async (name) => onRename?.(room.code, name)}
              initialEditText={forceEditText}
            />
          </div>
        </div>
        <PlayerNames room={room} />
      </RoomMainCell>
      <RulesetCell room={room} onShow={onShowRuleset} />
      <span className={styles.mode}>{modeLabel(room.mode)}</span>
      <RoomPlayers room={room} />
      <span className={clsx(styles.status, inGame ? styles.inGame : styles.waiting)}>
        <span className={styles.statusDot} />
        {inGame ? Messages.statusInGame() : Messages.statusWaiting()}
      </span>
      <RowTooltip title={Messages.yoursTooltip()} placement="top" enterDelay={400} disableInteractive={true}>
        <span className={clsx(styles.action, styles.yours)}>{Messages.yours()}</span>
      </RowTooltip>
    </div>
  );
};

/** A row's first cell: its name and players, with the room's game as a picture before them when there is one. */
const RoomMainCell = ({ art, children }: { art?: React.ReactNode; children: React.ReactNode }) =>
  art != null ? (
    <div className={clsx(styles.main, styles.mainWithArt)}>
      <span className={styles.roomArt}>{art}</span>
      <div className={styles.mainText}>{children}</div>
    </div>
  ) : (
    <div className={styles.main}>{children}</div>
  );

/** A room row's name line and its players. */
const RoomMain = ({
  room,
  onRename,
}: {
  room: PublicRoom;
  onRename?: (code: string, name: string) => Promise<void>;
}) => (
  <>
    <div className={styles.hostLine}>
      <FriendsOnlyMark room={room} />
      {onRename ? (
        <div className={styles.host}>
          <RoomNameField
            name={room.name ?? null}
            fallback={RoomNameMessages.defaultName(room.host)}
            canEdit={true}
            onSave={async (name) => onRename(room.code, name)}
            inButton={true}
          />
        </div>
      ) : (
        // A room its host didn't name: "alice's room" in grey, so a real name stands out.
        <div className={clsx(styles.host, !room.name && styles.unnamed)}>
          {room.name ?? RoomNameMessages.defaultName(room.host)}
        </div>
      )}
    </div>
    <PlayerNames room={room} />
  </>
);

export const RoomRow = React.memo(function RoomRow({
  room,
  joining,
  busy,
  onJoin,
  onShowRuleset,
  onRename,
  forceState,
  art,
}: {
  room: PublicRoom;
  joining: boolean;
  /** Another join is in progress. */
  busy: boolean;
  onJoin: (room: PublicRoom) => void;
  onShowRuleset?: (room: PublicRoom) => void;
  /** An admin account: the room's pencil, as its host has. */
  onRename?: (code: string, name: string) => Promise<void>;
  /** The room's game, before its name. */
  art?: React.ReactNode;
  forceState?: "hover" | "pressed";
}) {
  const inGame = room.status === "in-game";
  const disabled = !room.joinable;
  const tooltip = disabled ? Messages.fullTooltip() : inGame ? Messages.joinInGameTooltip() : Messages.joinTooltip();

  return (
    <RowTooltip title={tooltip} placement="top" enterDelay={600} disableInteractive={true}>
      <button
        type="button"
        className={clsx(
          styles.row,
          disabled && styles.disabled,
          forceState === "hover" && styles.hover,
          forceState === "pressed" && styles.pressed,
        )}
        aria-disabled={disabled || busy}
        data-room={room.code}
        onClick={() => {
          if (!disabled && !busy) {
            onJoin(room);
          }
        }}
      >
        <RoomMainCell art={art}>
          <RoomMain room={room} onRename={onRename} />
        </RoomMainCell>
        {room.lobby ? <span className={styles.ruleset} /> : <RulesetCell room={room} onShow={onShowRuleset} />}
        <span className={styles.mode} style={room.lobby ? { visibility: "hidden" } : undefined}>
          {modeLabel(room.mode)}
        </span>
        <RoomPlayers room={room} />
        <span className={clsx(styles.status, inGame ? styles.inGame : styles.waiting)}>
          <span className={styles.statusDot} />
          {inGame ? Messages.statusInGame() : Messages.statusWaiting()}
        </span>
        <span className={styles.action}>
          {joining ? (
            <CircularProgress color="inherit" size={14} />
          ) : disabled ? (
            Messages.full()
          ) : (
            <>
              {Messages.join()}
              <ChevronRightIcon style={{ fontSize: 18 }} />
            </>
          )}
        </span>
      </button>
    </RowTooltip>
  );
});

/**
 * The room's ruleset, left of the mode: a published ruleset's name (a click shows it), "Custom" for rules the host
 * changed (whatever they started from: the server's `basedOn` is not shown, since one change or many read the same;
 * the user's, 2026-10-12; a click shows the rules the room plays, as the room list has them), nothing for P+ default. Long names are cut, the whole name in the tooltip. Inside the row's
 * button, so it stops the click (and Enter / Space) from joining the room.
 */
const RulesetCell = ({ room, onShow }: { room: PublicRoom; onShow?: (room: PublicRoom) => void }) => {
  const r = room.ruleset;
  // Custom: a published ruleset edited (`basedOn`), or P+ default edited (mm names it "Custom").
  const custom = !!r && !r.code && (!!r.basedOn || r.name === "Custom");
  if (!r || (!r.code && !custom)) {
    return <span className={styles.ruleset} />;
  }
  // Custom rules can be shown when the server sent them (an older one did not).
  const showable = !!onShow && (!!r.code || !!roomCustomRuleset(room));
  const show = (e: React.SyntheticEvent) => {
    e.stopPropagation();
    e.preventDefault();
    onShow?.(room);
  };
  const cell = (
    <span
      className={clsx(styles.ruleset, !r.code && styles.rulesetCustom, showable && styles.rulesetLink)}
      role={showable ? "button" : undefined}
      tabIndex={showable ? 0 : undefined}
      data-ruleset-cell={r.code ?? "custom"}
      onClick={showable ? show : undefined}
      onKeyDown={
        showable
          ? (e) => {
              if (e.key === "Enter" || e.key === " ") {
                show(e);
              }
            }
          : undefined
      }
    >
      {r.code ? r.name : Messages.customRuleset()}
    </span>
  );
  if (!r.code) {
    return cell;
  }
  const full = Messages.rulesetTooltip(r.name, r.version, r.by);
  return (
    <RowTooltip title={full} placement="top" enterDelay={400} disableInteractive={true}>
      {cell}
    </RowTooltip>
  );
};
