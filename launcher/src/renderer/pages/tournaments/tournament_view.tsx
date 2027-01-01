import ArrowBackRoundedIcon from "@mui/icons-material/ArrowBackRounded";
import CheckCircleRoundedIcon from "@mui/icons-material/CheckCircleRounded";
import HowToRegOutlinedIcon from "@mui/icons-material/HowToRegOutlined";
import LinkRoundedIcon from "@mui/icons-material/LinkRounded";
import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import PersonOutlineRoundedIcon from "@mui/icons-material/PersonOutlineRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LiveGameEntry } from "@spectate/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";

import { useAccount, useIsAdmin } from "@/lib/hooks/use_account";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useSocial } from "@/lib/social/use_social";
import { useLiveGames } from "@/lib/spectate/use_spectate";
import { CHAT_POLL_MS, pollChat, setChatPage, unreadThreads, useTournamentChat } from "@/lib/tournaments/chat";
import { useUnsaved } from "@/lib/tournaments/drafts";
import type { FoundPlayer } from "@/lib/tournaments/find_player";
import { entryFor, tournamentPlayers } from "@/lib/tournaments/find_player";
import { liveGameOf, setPlayers, useWatchQueue } from "@/lib/tournaments/play";
import { useTournament } from "@/lib/tournaments/use_tournaments";

import { BracketView } from "./bracket_view";
import { DetailsTab } from "./details_tab";
import { EntrantsTab } from "./entrants_tab";
import { EventGame } from "./event_game";
import { FindPlayer } from "./find_player";
import { GameNeeded } from "./game_needed";
import { NextStep } from "./next_step";
import { EventPlatformLine, platformAlertCount, PlatformLine } from "./platform_bits";
import { PlayerPanel } from "./player_panel";
import { ResultsTab } from "./results_tab";
import { PreviewTab, SeedsTab } from "./seeds_tab";
import { SetPanel } from "./set_panel";
import type { EventContext } from "./shared";
import { phaseClass, phaseName, roleOf, settingsLine, startText } from "./shared";
import { staffAttention, StaffTab } from "./staff_tab";
import { PhaseIcon } from "./tournament_list";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";
import { EnterFirst, YouStrip } from "./you_strip";
import stripStyles from "./you_strip.module.css";

export type TournamentTab = "bracket" | "entrants" | "results" | "details" | "preview" | "seeds" | "staff";
/** Everyone's tabs, at the left; then the staff's, at the right of the bar. */
const PUBLIC_TABS: TournamentTab[] = ["bracket", "entrants", "results", "details"];
const STAFF_TABS: TournamentTab[] = ["preview", "seeds", "staff"];

export const TournamentRoute = () => {
  const { code } = useParams();
  return code ? <TournamentView key={code} code={code.toUpperCase()} /> : null;
};

/**
 * One tournament (docs/design/tournaments-ui.md §3.2): the head, the player's own state with its one action, and
 * the tabs. The event shown, the tab, the open set and the player looked up are in the address.
 */
const TournamentView = ({ code }: { code: string }) => {
  const navigate = useNavigate();
  const read = useTournament(code);
  const uid = useAccount((s) => (s.user && s.userData?.playKey ? s.user.uid : undefined));
  const adminAccount = useIsAdmin();
  const [params, setParams] = useSearchParams();
  const { showError, showSuccess } = useToasts();
  const openProfile = useProfileView((s) => s.open);
  const unreadCount = useTournamentChat(unreadThreads);
  const tournament = read.view;
  const unsaved = useUnsaved(tournament);

  const eventNumber = Number(params.get("event")) || tournament?.events[0]?.event || 1;
  const event = tournament?.events.find((e) => e.event === eventNumber) ?? tournament?.events[0];
  const role = tournament ? roleOf(tournament) : null;
  const tabParam = params.get("tab") as TournamentTab | null;
  const openSetId = params.get("set") != null ? Number(params.get("set")) : null;

  const setParam = useCallback(
    (changes: Record<string, string | null>) => {
      setParams(
        (before) => {
          const next = new URLSearchParams(before);
          for (const [key, value] of Object.entries(changes)) {
            if (value == null) {
              next.delete(key);
            } else {
              next.set(key, value);
            }
          }
          return next;
        },
        { replace: true },
      );
    },
    [setParams],
  );
  const openSet = useCallback((id: number | null) => setParam({ set: id == null ? null : String(id) }), [setParam]);

  // The player looked up (find_player.tsx): their panel, and their way through the bracket.
  const playerKey = params.get("player");
  const player = useMemo(
    () => (tournament && playerKey ? tournamentPlayers(tournament).find((p) => p.key === playerKey) : undefined),
    [tournament, playerKey],
  );
  const closePlayer = useCallback(() => setParam({ player: null }), [setParam]);

  // The chat bar's tabs for this tournament, while its page shows.
  const entered = tournament?.events.some((e) => e.you?.entry != null) ?? false;
  useEffect(() => {
    if (tournament) {
      setChatPage({
        code,
        name: tournament.name,
        uid,
        staff: role != null || adminAccount,
        entered,
        canPost: entered || role != null || adminAccount,
      });
    }
  }, [code, tournament?.name, uid, role, adminAccount, entered]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => setChatPage(null), []);
  const streamOn = useSocial((s) => s.state.status === "online");
  useEffect(() => {
    if (streamOn) {
      // (What was said while there was no stream.)
      void pollChat();
      return;
    }
    const timer = setInterval(() => document.visibilityState === "visible" && void pollChat(), CHAT_POLL_MS);
    return () => clearInterval(timer);
  }, [streamOn]);

  // The sets whose game is on the Spectate list (looked at only while an event runs).
  const running = event?.state === "running";
  const liveGames = useRunningGames(running);
  const live = useMemo(() => {
    const map = new Map<number, LiveGameEntry>();
    // (An Other Games set has no watching: tournaments.md §19.1.)
    if (tournament && event?.bracket && liveGames && !event.settings.game) {
      for (const set of event.bracket.sets) {
        if (set.status === "ready") {
          const game = liveGameOf(liveGames, setPlayers(event, set), {
            code: tournament.code,
            event: event.event,
            set: set.id,
          });
          if (game) {
            map.set(set.id, game);
          }
        }
      }
    }
    return map;
  }, [tournament, event, liveGames]);
  const onWatch = useCallback(
    (game: LiveGameEntry) => {
      if (!uid) {
        return;
      }
      void window.launcher.spectate.watch(uid, game.id).then((result) => {
        if (!result.ok) {
          showError(result.message);
        }
      });
    },
    [uid, showError],
  );

  // `watch=1` with a set (the website's Watch link, common/brawl_link.ts): its game is watched once the
  // tournament is read, or waited for when it has not started ("Watch when it starts"); asked once, then the
  // address is the set's alone.
  const watchAsked = params.get("watch") === "1";
  useEffect(() => {
    if (!watchAsked || !event || openSetId == null) {
      return;
    }
    const set = event.bracket?.sets.find((s) => s.id === openSetId);
    if (!set) {
      return;
    }
    const game = live.get(set.id);
    const uids = setPlayers(event, set);
    if (game) {
      onWatch(game);
    } else if (running && liveGames == null) {
      // The Spectate list is not read yet: wait for it before deciding.
      return;
    } else if (set.status === "ready" && uids && !event.settings.game) {
      useWatchQueue.getState().queue({ code, event: event.event, set: set.id, uids });
    }
    setParam({ watch: null });
  }, [watchAsked, event, openSetId, live, liveGames, running, onWatch, code, setParam]);

  const ctx: EventContext | null = useMemo(() => {
    if (!tournament || !event) {
      return null;
    }
    return {
      tournament,
      event,
      skew: read.skew,
      uid,
      role,
      canModerate: role != null,
      canAdmin: role === "owner" || role === "admin",
      entryById: new Map(event.entries.map((e) => [e.id, e])),
      openSet,
    };
  }, [tournament, event, read.skew, uid, role, openSet]);

  if (!tournament || !event || !ctx) {
    return (
      <div className={styles.page}>
        <div className={styles.head}>
          <IconButton size="small" aria-label={Messages.tournaments()} onClick={() => navigate("/main/tournaments")}>
            <ArrowBackRoundedIcon fontSize="small" />
          </IconButton>
        </div>
        <p className={styles.notice}>{read.error ?? Messages.loading()}</p>
      </div>
    );
  }

  const owner = tournament.staff.find((s) => s.role === "owner" && !s.banned);
  const starts = startText(tournament.startsAt);
  const openSetObject = openSetId != null ? event.bracket?.sets.find((s) => s.id === openSetId) : undefined;
  const unsavedMark = (
    <Tooltip title={Messages.unsaved()} placement="top" disableInteractive={true}>
      <span className={styles.unsavedDot} aria-label={Messages.unsaved()} />
    </Tooltip>
  );
  const attention = role ? staffAttention(tournament).length + unreadCount + platformAlertCount(tournament) : 0;
  const anyResult = event.bracket?.sets.some((s) => s.status === "done") ?? false;
  const started = event.bracket != null;
  // The bracket is everyone's from the start on; before it, once its staff published it (as on start.gg). Until
  // then the staff have it as a preview, with the seeds, at the right of the bar.
  const published = !started && event.settings.bracketPublished === true && event.preview != null;
  const shown: Record<TournamentTab, boolean> = {
    bracket: started || published,
    entrants: true,
    results: anyResult,
    details: true,
    preview: role != null && !started && !event.platform,
    seeds: role != null && !started && !event.platform,
    staff: role != null,
  };
  const tab: TournamentTab = tabParam && shown[tabParam] ? tabParam : shown.bracket ? "bracket" : "entrants";
  const tabName: Record<TournamentTab, string> = {
    bracket: Messages.bracket(),
    entrants: Messages.entrants(),
    results: Messages.results(),
    details: Messages.details(),
    preview: Messages.preview(),
    seeds: Messages.seeds(),
    staff: Messages.staff(),
  };
  const first = shown.bracket ? "bracket" : "entrants";
  const tabButton = (t: TournamentTab) =>
    shown[t] && (
      <button
        key={t}
        type="button"
        role="tab"
        aria-selected={tab === t}
        className={clsx(styles.tab, tab === t && styles.tabOn)}
        data-testid={`tournament-tab-${t}`}
        onClick={() => setParam({ tab: t === first ? null : t, set: null, player: null })}
      >
        {tabName[t]}
        {t === "staff" && attention > 0 && <span className={styles.badge}>{attention}</span>}
        {t === "details" && ctx.canAdmin && unsaved.some((n) => n === 0 || n === event.event) && unsavedMark}
      </button>
    );
  // A player's panel: over the event they are in, on its first tab, the bracket once there is one.
  const showPlayer = (found: FoundPlayer) =>
    setParam({ player: found.key, event: String(entryFor(found, event.event).event.event), tab: null, set: null });
  const shownEntry = player?.entries.find((e) => e.event === event)?.entry.id ?? null;
  const copyLink = () => {
    // The tournament's page on the website (tournaments.md decision 13), for when it is there.
    void window.launcher.accounts
      .getServiceUrls()
      .then((urls) => navigator.clipboard.writeText(`${urls.website}/t/${tournament.code}`))
      .then(() => showSuccess(Messages.linkCopied()));
  };
  const takesPart = tournament.state === "open" && (tournament.platform == null || event.platform != null);
  const taking = event.state === "registration" || event.state === "check-in";
  const own = event.you?.entry != null ? ctx.entryById.get(event.you.entry) : undefined;
  const eventCtx = { ...ctx, entryById: new Map(event.entries.map((entry) => [entry.id, entry])) };

  return (
    <div className={styles.page} data-testid="tournament-page">
      <div className={styles.head}>
        <IconButton size="small" aria-label={Messages.tournaments()} onClick={() => navigate("/main/tournaments")}>
          <ArrowBackRoundedIcon fontSize="small" />
        </IconButton>
        <h1 className={clsx(styles.title, styles.tournamentTitle)} title={tournament.name}>
          {tournament.name}
        </h1>
        {tournament.featured && (
          <Tooltip title={Messages.featured()} placement="top" disableInteractive={true}>
            <StarRoundedIcon className={styles.star} aria-label={Messages.featured()} />
          </Tooltip>
        )}
        <span className={clsx(styles.phase, phaseClass(tournament.phase))}>
          <PhaseIcon phase={tournament.phase} />
          {phaseName(tournament.phase)}
        </span>
        <span className={styles.grow} />
        <FindPlayer tournament={tournament} event={event.event} onPick={showPlayer} />
        <Tooltip title={Messages.copyLink()} placement="left" disableInteractive={true}>
          <IconButton size="small" aria-label={Messages.copyLink()} data-testid="tournament-link" onClick={copyLink}>
            <LinkRoundedIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </div>
      <div className={styles.facts}>
        {owner && (
          <button
            type="button"
            className={styles.listOwner}
            onClick={() =>
              openProfile({
                uid: owner.uid,
                displayName: owner.displayName,
                connectCode: owner.connectCode ?? undefined,
              })
            }
          >
            {owner.displayName}
          </button>
        )}
        {starts && <span>{starts}</span>}
      </div>
      {/* Played from a start.gg or parry.gg tournament: which, and where the player stands with it. */}
      <PlatformLine tournament={tournament} uid={uid} />

      {/* The tournament's events: a tab each, marked when the player is entered in it; as many lines as they take. */}
      {tournament.events.length > 1 && (
        <div className={styles.eventBar}>
          <div className={clsx(styles.seg, styles.eventTabs)} role="tablist">
            {tournament.events.map((e) => (
              <button
                key={e.event}
                type="button"
                role="tab"
                aria-selected={e === event}
                className={clsx(e === event && styles.segOn)}
                data-testid={`event-${e.event}`}
                onClick={() =>
                  setParam({
                    event: String(e.event),
                    set: null,
                    ...(player?.entries.some((entry) => entry.event === e) ? {} : { player: null }),
                  })
                }
              >
                {e.state === "check-in" && e.you?.entry != null && !e.you.checkedIn ? (
                  <Tooltip title={Messages.notCheckedIn()} placement="top" disableInteractive={true}>
                    <HowToRegOutlinedIcon
                      className={stripStyles.owed}
                      style={{ fontSize: 16 }}
                      aria-label={Messages.notCheckedIn()}
                    />
                  </Tooltip>
                ) : e.you?.entry != null ? (
                  <Tooltip title={Messages.entered()} placement="top" disableInteractive={true}>
                    <CheckCircleRoundedIcon
                      className={styles.ok}
                      style={{ fontSize: 15 }}
                      aria-label={Messages.entered()}
                    />
                  </Tooltip>
                ) : e.settings.players === 2 ? (
                  <PeopleAltOutlinedIcon style={{ fontSize: 15 }} />
                ) : (
                  <PersonOutlineRoundedIcon style={{ fontSize: 15 }} />
                )}
                <span className={styles.segName} title={e.name}>
                  {e.name}
                </span>
                <span className={styles.segCount}>{e.entries.length}</span>
                {ctx.canAdmin && e !== event && unsaved.includes(e.event) && unsavedMark}
              </button>
            ))}
          </div>
        </div>
      )}
      {/* The event shown, on one line: what it is, then where the player stands in it and what they do. */}
      <div className={styles.eventLine}>
        <span className={styles.eventFacts}>
          <EventGame settings={event.settings} />
          {settingsLine(event.settings).map((fact) => (
            <span key={fact}>{fact}</span>
          ))}
          <span className={styles.factIcon}>
            {event.settings.players === 2 ? (
              <PeopleAltOutlinedIcon style={{ fontSize: 15 }} />
            ) : (
              <PersonOutlineRoundedIcon style={{ fontSize: 15 }} />
            )}
            {/* (A linked event's entrants are the platform's, and so is its cap.) */}
            {event.platform ? event.entries.length : `${event.entries.length}/${event.settings.cap}`}
          </span>
        </span>
        {/* A linked event: the platform's plate, which opens the event there, and whether it answers. */}
        <EventPlatformLine ctx={eventCtx} />
        {/* (A linked tournament's event that follows none there has nothing to enter.) */}
        {takesPart &&
          (uid ? (
            <YouStrip
              key={event.event}
              ctx={eventCtx}
              onOpen={(set) => setParam({ set: String(set), tab: null })}
              onEntrants={() => setParam({ tab: "entrants" })}
            />
          ) : (
            taking && <EnterFirst />
          ))}
      </div>
      {/* Its game or a disc is missing here: said while entering and waiting, before a set is called. */}
      {uid && takesPart && (taking || (event.state === "running" && own != null && !own.out && own.place == null)) && (
        <GameNeeded key={`needed-${event.event}`} settings={event.settings} />
      )}

      {/* What its admins do next: publish it, open check-in, start the event. */}
      <NextStep key={`next-${event.event}`} ctx={ctx} />

      <div className={styles.tabs} role="tablist">
        {PUBLIC_TABS.map(tabButton)}
        <span className={styles.grow} />
        {STAFF_TABS.map(tabButton)}
      </div>

      <div className={styles.body}>
        {tab === "bracket" && (
          <BracketView
            key={event.event}
            ctx={ctx}
            live={live}
            onWatch={onWatch}
            preview={started ? undefined : event.preview?.sets}
            follow={shownEntry}
          />
        )}
        {tab === "entrants" && <EntrantsTab ctx={ctx} />}
        {tab === "results" && <ResultsTab ctx={ctx} />}
        {tab === "details" && (
          <DetailsTab
            ctx={ctx}
            onDeleted={() => navigate("/main/tournaments")}
            onEvent={(e) => setParam({ event: String(e) })}
          />
        )}
        {tab === "preview" && <PreviewTab ctx={ctx} />}
        {tab === "seeds" && <SeedsTab ctx={ctx} />}
        {tab === "staff" && role && (
          <StaffTab ctx={ctx} onOpen={(e, set) => setParam({ event: String(e), set: String(set), tab: null })} />
        )}
        {openSetObject ? (
          <SetPanel ctx={ctx} set={openSetObject} game={live.get(openSetObject.id)} onWatch={onWatch} />
        ) : (
          player && (
            <PlayerPanel
              ctx={ctx}
              player={player}
              live={live}
              onWatch={onWatch}
              onOpen={(e, set) => setParam({ event: String(e), set: String(set) })}
              onPlayer={(key) => setParam({ player: key })}
              onClose={closePlayer}
            />
          )
        )}
      </div>
    </div>
  );
};

/** The Spectate list, only while an event runs (the Spectate page's own: the social stream's live games feed). */
function useRunningGames(running: boolean): LiveGameEntry[] | undefined {
  const { query } = useLiveGames(undefined, { enabled: running });
  return running ? query.data?.games : undefined;
}
