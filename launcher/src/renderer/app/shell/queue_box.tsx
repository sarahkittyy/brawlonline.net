import type { BrawlbackJoinedRoom, BrawlbackMatch } from "@dolphin/brawlback/types";
import { BRAWLBACK_NAME } from "@dolphin/brawlback/types";
import CloseIcon from "@mui/icons-material/Close";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import TimerOutlinedIcon from "@mui/icons-material/TimerOutlined";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { QueueMode, QueueState, SocialPlayer } from "@social/types";
import { clsx } from "clsx";
import log from "electron-log";
import React from "react";

import { BrawlbackMark } from "@/components/brawlback/brawlback_mark";
import { MainPicture } from "@/components/main_picture/main_picture";
import { useMainPictureUrl } from "@/components/profile/character_icon";
import { SocialMessages } from "@/components/social/social.messages";
import { WiiMark } from "@/components/wii_icon";
import { brawlbackMatchLook, useBrawlbackState } from "@/lib/brawlback/use_brawlback";
import { QueueMessages } from "@/lib/queue/queue.messages";
import { formatClock, formatEta } from "@/lib/queue/queue_eta";
import type { LauncherSearch } from "@/lib/queue/use_launcher_search";
import { useLauncherSearch } from "@/lib/queue/use_launcher_search";
import { useRoomList } from "@/lib/social/use_room_list";
import { useSocial } from "@/lib/social/use_social";
import { useNow } from "@/lib/spectate/use_spectate";
import { GameArt } from "@/pages/home/mods/game_art";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";
import { useServices } from "@/services";

import styles from "./queue_box.module.css";

export function queueModeName(mode: QueueMode): string {
  switch (mode) {
    case "ranked":
      return SpectateMessages.modeRanked();
    case "unranked":
      return SpectateMessages.modeUnranked();
    case "direct":
      return SpectateMessages.modeDirect();
    case "twos":
      return SpectateMessages.modeTwos();
  }
}

/**
 * The player's search or match, above their card in the sidebar (docs/design/launcher-redesign.md §7). The game
 * searches (the player waits in Online Training, as before); this only shows it, on every page, so a player browsing
 * the launcher sees at once when their game is found. Searching: the mode, how long, and the ETA (2v2: the partner).
 * In a match: the opponent and the game's score, in the selected-page frame. In the folded sidebar (§14) the box is
 * the dot and the search's time, or the opponent and the score; the rest is in its tooltip.
 *
 * Brawlback crossplay (docs/design/brawlback-crossplay.md): which matchmaking the player is on shows here. A search
 * that also runs on Brawlback has Brawlback's mark after its line; a match Brawlback made (our game is closed then,
 * so there is no search or match of ours) shows in the box instead, under Brawlback's mark and name. A Brawlback room
 * the player waits in (Other Games) shows the same way, with its name and players, until its host starts the game.
 */
export const QueueBox = React.memo(function QueueBox({ folded = false }: { folded?: boolean }) {
  const queue = useSocial((s) => s.state.queue ?? null);
  const launcherSearch = useLauncherSearch((s) => s.search);
  const brawlback = useBrawlbackState();
  if (brawlback?.match) {
    return <BrawlbackMatchBox match={brawlback.match} folded={folded} />;
  }
  if (queue) {
    return <QueueBoxView queue={queue} folded={folded} brawlback={brawlback != null && brawlback.queue !== "idle"} />;
  }
  if (launcherSearch) {
    return <LauncherSearchBox search={launcherSearch} folded={folded} />;
  }
  if (brawlback?.room) {
    return <BrawlbackRoomBox room={brawlback.room} folded={folded} />;
  }
  return null;
});

/**
 * A search of several games from the launcher (docs/design/every-game.md §6): the search's box with the games'
 * pictures where a 2v2 search has the partner, and a cancel. Its match sends the game to that mode's character select.
 */
const LauncherSearchBox = ({ search, folded }: { search: LauncherSearch; folded: boolean }) => {
  const { backendService } = useServices();
  const cancel = () => {
    useLauncherSearch.getState().set(null);
    void backendService.cancelSearch().catch((e) => log.warn("Ending the launcher search failed", e));
  };
  return <LauncherSearchBoxView search={search} folded={folded} onCancel={cancel} />;
};

export const LauncherSearchBoxView = ({
  search,
  folded = false,
  onCancel,
}: {
  search: LauncherSearch;
  folded?: boolean;
  onCancel: () => void;
}) => {
  const now = useNow(1000);
  const elapsed = Math.max(0, (now - search.since) / 1000);
  const games = (
    <div className={clsx(styles.sub, styles.partner)}>
      {search.games.map((g) => (
        <GameArt key={g.item.key} item={g.item} coversUrl={search.coversUrl} size={18} />
      ))}
    </div>
  );
  const text = (
    <div className={styles.text}>
      <div className={styles.mode}>{queueModeName(search.mode)}</div>
      <div className={styles.sub}>{QueueMessages.searching(formatClock(elapsed))}</div>
      {games}
    </div>
  );
  const close = (
    <Tooltip title={SocialMessages.cancel()}>
      <IconButton size="small" className={styles.cancel} onClick={onCancel} data-testid="launcher-search-cancel">
        <CloseIcon fontSize="small" />
      </IconButton>
    </Tooltip>
  );
  if (folded) {
    return (
      <Tooltip title={<div className={styles.tip}>{text}</div>} placement="right">
        <div
          className={clsx(styles.box, styles.folded)}
          data-testid="queue-box"
          data-state="searching"
          data-matchmaking="launcher"
        >
          <span className={styles.pulse} aria-hidden={true} />
          <div className={styles.sub}>{formatClock(elapsed)}</div>
        </div>
      </Tooltip>
    );
  }
  return (
    <div className={styles.box} data-testid="queue-box" data-state="searching" data-matchmaking="launcher">
      <span className={styles.pulse} aria-hidden={true} />
      {text}
      {close}
    </div>
  );
};

export const QueueBoxView = ({
  queue,
  eta,
  folded = false,
  brawlback = false,
}: {
  queue: QueueState;
  eta?: number | null;
  folded?: boolean;
  /** The search also runs on Brawlback's matchmaking. */
  brawlback?: boolean;
}) => {
  if (queue.state === "playing") {
    return <PlayingBox queue={queue} folded={folded} />;
  }
  return <SearchingBox queue={queue} eta={eta} folded={folded} brawlback={brawlback} />;
};

const SearchingBox = ({
  queue,
  eta: etaOverride,
  folded,
  brawlback,
}: {
  queue: Extract<QueueState, { state: "searching" }>;
  eta?: number | null;
  folded: boolean;
  brawlback: boolean;
}) => {
  const now = useNow(1000);
  const { query } = useRoomList();
  const since = Date.parse(queue.since);
  const elapsed = Number.isFinite(since) ? (now - since) / 1000 : 0;
  const etas = query.data?.queueEta;
  const eta =
    etaOverride !== undefined
      ? etaOverride
      : etas && (queue.mode === "ranked" || queue.mode === "unranked")
      ? etas[queue.mode]
      : undefined;
  const text = (
    <div className={styles.text}>
      <div className={styles.mode}>{queueModeName(queue.mode)}</div>
      <div className={clsx(styles.sub, brawlback && styles.also)}>
        {QueueMessages.searching(formatClock(elapsed))}
        {brawlback && <BrawlbackMark size={12} />}
      </div>
      {queue.partner ? (
        <div className={clsx(styles.sub, styles.partner)}>
          <PlayerPicture player={queue.partner} size={18} />
          <span className={styles.ellipsis}>{queue.partner.displayName}</span>
        </div>
      ) : (
        eta !== undefined && (
          <div className={clsx(styles.sub, styles.eta)}>
            <TimerOutlinedIcon className={styles.etaIcon} />
            {formatEta(eta)}
          </div>
        )
      )}
    </div>
  );
  if (folded) {
    return (
      <Tooltip title={<div className={styles.tip}>{text}</div>} placement="right">
        <div className={clsx(styles.box, styles.folded)} data-testid="queue-box" data-state="searching">
          <span className={styles.pulse} aria-hidden={true} />
          <div className={styles.sub}>{formatClock(elapsed)}</div>
          {brawlback && <BrawlbackMark size={12} className={styles.foldedMark} />}
        </div>
      </Tooltip>
    );
  }
  return (
    <div className={styles.box} data-testid="queue-box" data-state="searching">
      <span className={styles.pulse} aria-hidden={true} />
      {text}
    </div>
  );
};

const PlayingBox = ({ queue, folded }: { queue: Extract<QueueState, { state: "playing" }>; folded: boolean }) => {
  const opponents = queue.opponents.map((p, i) => (
    <React.Fragment key={p.uid}>
      {i > 0 && ` ${SpectateMessages.and()} `}
      {p.wii && <WiiMark className={styles.wii} />}
      {p.displayName}
    </React.Fragment>
  ));
  const score = `${queue.wins[0]}-${queue.wins[1]}`;
  const text = (
    <div className={styles.text}>
      <div className={styles.mode}>{queueModeName(queue.mode)}</div>
      <div className={clsx(styles.sub, styles.ellipsis, styles.opponents)}>
        {SpectateMessages.vs()} {opponents}
      </div>
      <div className={styles.sub}>{SpectateMessages.gameScore(queue.game, score)}</div>
    </div>
  );
  const picture = queue.opponents[0] && <PlayerPicture player={queue.opponents[0]} size={folded ? 24 : 32} />;
  if (folded) {
    return (
      <Tooltip title={<div className={styles.tip}>{text}</div>} placement="right">
        <div className={clsx(styles.box, styles.playing, styles.folded)} data-testid="queue-box" data-state="playing">
          {picture}
          <div className={styles.sub}>{score}</div>
        </div>
      </Tooltip>
    );
  }
  return (
    <div className={clsx(styles.box, styles.playing)} data-testid="queue-box" data-state="playing">
      {picture}
      {text}
    </div>
  );
};

/** What a Brawlback match waits on before its game runs, in the launcher's words for it. */
const brawlbackPhaseText = (phase: BrawlbackMatch["phase"]): string | null => {
  switch (phase) {
    case "closing":
    case "starting":
      return ModsMessages.opening();
    case "connecting":
    case "synchronizing":
      return SocialMessages.connecting();
    case "playing":
      return null;
  }
};

/**
 * A match Brawlback's matchmaking made, played in Brawlback's Dolphin: Brawlback's mark where a match of ours has the
 * opponent's picture (Brawlback sends names only), its name where ours has the mode, and the opponents. Until its game
 * runs the mark sits in a turning ring over what it waits on; then the box takes the playing frame, as a match of ours.
 */
export const BrawlbackMatchBox = ({ match, folded = false }: { match: BrawlbackMatch; folded?: boolean }) => {
  const look = brawlbackMatchLook(match);
  const opponents = match.opponents.join(` ${SpectateMessages.and()} `);
  const phase = brawlbackPhaseText(match.phase);
  const text = (
    <div className={styles.text}>
      <div className={styles.mode}>{BRAWLBACK_NAME}</div>
      {opponents && (
        <div className={clsx(styles.sub, styles.ellipsis)}>
          {SpectateMessages.vs()} {opponents}
        </div>
      )}
      {phase && <div className={styles.sub}>{phase}</div>}
    </div>
  );
  const size = folded ? 26 : 32;
  const picture = (
    <span className={styles.brawlback} style={{ width: size, height: size }}>
      <BrawlbackMark size={look === "starting" ? size * 0.5 : size * 0.75} />
      {look === "starting" && <CircularProgress size={size} thickness={2.4} color="inherit" className={styles.ring} />}
    </span>
  );
  const className = clsx(styles.box, look === "playing" && styles.playing, folded && styles.folded);
  if (folded) {
    return (
      <Tooltip title={<div className={styles.tip}>{text}</div>} placement="right">
        <div className={className} data-testid="queue-box" data-state={look} data-matchmaking="brawlback">
          {picture}
        </div>
      </Tooltip>
    );
  }
  return (
    <div className={className} data-testid="queue-box" data-state={look} data-matchmaking="brawlback">
      {picture}
      {text}
    </div>
  );
};

/**
 * A Brawlback room the player is in (Home > Other Games), waiting for its host to start the game: Brawlback's mark and
 * name as its match's box, the room's name and its players. Quiet: no ring, no playing frame. Folded: the mark over
 * the players.
 */
export const BrawlbackRoomBox = ({ room, folded = false }: { room: BrawlbackJoinedRoom; folded?: boolean }) => {
  const players = ModsMessages.roomPlayers(room.players, room.maxPlayers);
  const text = (
    <div className={styles.text}>
      <div className={styles.mode}>{BRAWLBACK_NAME}</div>
      <div className={clsx(styles.sub, styles.ellipsis)}>{room.name}</div>
      <div className={clsx(styles.sub, styles.eta)}>
        <PersonOutlineIcon className={styles.etaIcon} />
        {players}
      </div>
    </div>
  );
  const size = folded ? 26 : 32;
  const picture = (
    <span className={styles.brawlback} style={{ width: size, height: size }}>
      <BrawlbackMark size={size * 0.75} />
    </span>
  );
  if (folded) {
    return (
      <Tooltip title={<div className={styles.tip}>{text}</div>} placement="right">
        <div
          className={clsx(styles.box, styles.folded)}
          data-testid="queue-box"
          data-state="room"
          data-matchmaking="brawlback"
        >
          {picture}
          <div className={styles.sub}>{players}</div>
        </div>
      </Tooltip>
    );
  }
  return (
    <div className={styles.box} data-testid="queue-box" data-state="room" data-matchmaking="brawlback">
      {picture}
      {text}
    </div>
  );
};

/**
 * A player's main's stock icon (or the icon an admin set in its place); without one (no main shown, no disc) the
 * dotted outline, as the player's own card.
 */
const PlayerPicture = ({ player, size }: { player: SocialPlayer; size: number }) => {
  const url = useMainPictureUrl(player.main, player.mainIcon);
  return <MainPicture url={url ?? null} size={size} />;
};
