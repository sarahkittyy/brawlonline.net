import type {
  PromotedTournament,
  TournamentListEvent,
  TournamentListItem,
  TournamentPhase,
} from "@accounts/tournament_types";
import EditNoteRoundedIcon from "@mui/icons-material/EditNoteRounded";
import EmojiEventsOutlinedIcon from "@mui/icons-material/EmojiEventsOutlined";
import HowToRegOutlinedIcon from "@mui/icons-material/HowToRegOutlined";
import LinkRoundedIcon from "@mui/icons-material/LinkRounded";
import NotInterestedRoundedIcon from "@mui/icons-material/NotInterestedRounded";
import PeopleAltOutlinedIcon from "@mui/icons-material/PeopleAltOutlined";
import PersonAddAltOutlinedIcon from "@mui/icons-material/PersonAddAltOutlined";
import PersonOutlineRoundedIcon from "@mui/icons-material/PersonOutlineRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { useAccount } from "@/lib/hooks/use_account";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import { errorText, tournamentApi } from "@/lib/tournaments/api";
import { mainGameOf } from "@/lib/tournaments/event_games";
import { owesCheckIn } from "@/lib/tournaments/news";
import { act, calledSets, useTournamentList, useTournaments } from "@/lib/tournaments/use_tournaments";

import { GameName } from "./event_game";
import { openOutside, PlatformPlate, SitePlate, YourLinks } from "./platform_bits";
import { dayText, phaseClass, phaseName, siteName, startText } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/** A phase's icon: with its word, never alone. */
export const PhaseIcon = ({ phase }: { phase: TournamentPhase }) => {
  const style = { fontSize: 16 };
  switch (phase) {
    case "draft":
      return <EditNoteRoundedIcon style={style} />;
    case "registration":
      return <PersonAddAltOutlinedIcon style={style} />;
    case "check-in":
      return <HowToRegOutlinedIcon style={style} />;
    case "running":
      return <span className={styles.liveDot} />;
    case "complete":
      return <EmojiEventsOutlinedIcon style={style} />;
    case "cancelled":
      return <NotInterestedRoundedIcon style={style} />;
  }
};

/**
 * The Tournaments page (docs/design/tournaments-ui.md §3.1): the list's three parts as the server orders them, each
 * left out when empty, and Create. The promoted ones, held on other sites, are under Featured after our own.
 */
export const TournamentList = () => {
  const { list, error } = useTournamentList();
  // While only admin accounts create tournaments (`pp-admin tournament who-creates admins`), the server says so.
  const canCreate = useAccount((s) => s.user != null && s.userData?.playKey != null) && list?.canCreate !== false;
  const [creating, setCreating] = useState(false);
  const parts: [string, TournamentListItem[], PromotedTournament[]][] = list
    ? [
        [Messages.yours(), list.mine, []],
        [Messages.featured(), list.featured, (list.promoted ?? []).filter((promo) => siteName(promo.url) != null)],
        [Messages.all(), list.others, []],
      ]
    : [];
  const empty = list != null && parts.every(([, items, promoted]) => items.length + promoted.length === 0);
  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <h1 className={styles.title}>{Messages.tournaments()}</h1>
        <span className={styles.grow} />
        {canCreate && (
          <Button
            variant="outlined"
            color="inherit"
            size="small"
            className={styles.plainButton}
            data-testid="tournament-create"
            onClick={() => setCreating(true)}
          >
            {Messages.create()}
          </Button>
        )}
      </div>
      <div className={styles.listScroll}>
        <YourLinks />
        {list == null && !error && <p className={styles.notice}>{Messages.loading()}</p>}
        {list == null && error && <p className={styles.notice}>{error}</p>}
        {empty && <p className={styles.notice}>{Messages.none()}</p>}
        {parts.map(
          ([heading, items, promoted]) =>
            items.length + promoted.length > 0 && (
              <section key={heading} className={styles.listPart}>
                <h2 className={styles.partHeading}>{heading}</h2>
                <div className={styles.listPanel}>
                  <ListHead />
                  <ul className={styles.rows}>
                    {items.map((item) => (
                      <ListRow key={item.code} item={item} />
                    ))}
                    {promoted.map((promo) => (
                      <PromotedRow key={`promo-${promo.id}`} promo={promo} />
                    ))}
                  </ul>
                </div>
              </section>
            ),
        )}
      </div>
      <CreateDialog open={creating} onClose={() => setCreating(false)} />
    </div>
  );
};

/** The table's column names, once over each part: the rows under it share its columns. */
const ListHead = () => (
  <div className={clsx(styles.listRow, styles.listHead)} aria-hidden={true}>
    <span />
    <span>{Messages.name()}</span>
    <span className={styles.listGame}>{Messages.gameWord()}</span>
    <span>{Messages.owner()}</span>
    <span>{Messages.entrants()}</span>
    <span>{Messages.starts()}</span>
  </div>
);

/** What a tournament of the player's own wants of them, or how it went for them; nothing while they only wait. */
const YourPart = ({ item }: { item: TournamentListItem }) => {
  const called = useTournaments((s) => calledSets(s.reads).some((c) => c.tournament.code === item.code));
  if (item.state !== "open") {
    return null;
  }
  const due = called ? Messages.called() : item.events.some(owesCheckIn) ? Messages.checkInAct() : null;
  if (due) {
    return (
      <span className={clsx(styles.yourPart, styles.yourPartDue)} data-testid={`your-part-${item.code}`}>
        {due}
      </span>
    );
  }
  const parts = item.events.flatMap((event) => {
    const you = event.you;
    if (!you) {
      return [];
    }
    if (you.entered) {
      return you.out ? [Messages.dq()] : you.place != null ? [Messages.place(you.place)] : [];
    }
    return you.note?.what === "missed-check-in" ? [Messages.missedCheckIn()] : [];
  });
  return parts.length > 0 ? (
    <span className={styles.yourPart} data-testid={`your-part-${item.code}`}>
      {[...new Set(parts)].join(", ")}
    </span>
  ) : null;
};

/** How many games' pictures a row has room for. */
const ROW_GAMES = 3;

/** The games its events play, each once: one by its picture and name, several by their pictures. */
const ListGames = ({ events }: { events: TournamentListEvent[] }) => {
  const seen = new Set<string>();
  const games = events.filter((e) => {
    // (An older server does not say.)
    const key = e.game != null ? `other ${e.game}` : e.pluginGame != null ? mainGameOf(e.pluginGame).id : null;
    return key != null && !seen.has(key) && seen.add(key);
  });
  const shown = games.length > ROW_GAMES ? games.slice(0, ROW_GAMES - 1) : games;
  return (
    <span className={styles.listGame} data-several={games.length > 1 || undefined}>
      {shown.map((e) => (
        <GameName key={e.event} otherGame={e.game} pluginGame={e.pluginGame} />
      ))}
      {shown.length < games.length && <span>+{games.length - shown.length}</span>}
    </span>
  );
};

const ListRow = ({ item }: { item: TournamentListItem }) => {
  const navigate = useNavigate();
  const openProfile = useProfileView((s) => s.open);
  const starts = startText(item.startsAt);
  const open = () => navigate(`/main/tournaments/${item.code}`);
  const owner = item.owner;
  return (
    <li>
      <div
        role="button"
        tabIndex={0}
        className={styles.listRow}
        data-testid={`tournament-row-${item.code}`}
        onClick={open}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            open();
          }
        }}
      >
        <span className={clsx(styles.phase, phaseClass(item.phase))}>
          <PhaseIcon phase={item.phase} />
          {phaseName(item.phase)}
        </span>
        <span className={styles.listName}>
          <span className={styles.listTitle}>{item.name}</span>
          <YourPart item={item} />
          {item.platform && <PlatformPlate platform={item.platform} />}
          {item.featured && (
            <Tooltip title={Messages.featured()} placement="top" disableInteractive={true}>
              <StarRoundedIcon className={styles.star} aria-label={Messages.featured()} />
            </Tooltip>
          )}
          {!item.listed && (
            <Tooltip title={Messages.unlisted()} placement="top" disableInteractive={true}>
              <LinkRoundedIcon className={styles.quietIcon} aria-label={Messages.unlisted()} />
            </Tooltip>
          )}
        </span>
        <ListGames events={item.events} />
        <span className={styles.listBy}>
          {/* The owner is a person: their name opens their profile, as a name does everywhere. */}
          {owner ? (
            <button
              type="button"
              className={styles.listOwner}
              onClick={(e) => {
                e.stopPropagation();
                openProfile({
                  uid: owner.uid,
                  displayName: owner.displayName ?? undefined,
                  connectCode: owner.connectCode ?? undefined,
                });
              }}
              onKeyDown={(e) => e.stopPropagation()}
            >
              {owner.displayName}
            </button>
          ) : (
            item.by
          )}
        </span>
        <span className={styles.listEvents}>
          {item.events.map((event) => (
            <Tooltip key={event.event} title={event.name} placement="top" disableInteractive={true}>
              <span className={styles.eventChip}>
                {event.players === 2 ? (
                  <PeopleAltOutlinedIcon style={{ fontSize: 15 }} />
                ) : (
                  <PersonOutlineRoundedIcon style={{ fontSize: 15 }} />
                )}
                {event.entries}/{event.cap}
              </span>
            </Tooltip>
          ))}
        </span>
        <span className={styles.listStart}>{starts}</span>
      </div>
    </li>
  );
};

/** One held on another site: its name, the site and its day; the row opens its page there in the browser. */
const PromotedRow = ({ promo }: { promo: PromotedTournament }) => {
  const open = () => openOutside(promo.url);
  return (
    <li>
      <div
        role="link"
        tabIndex={0}
        className={clsx(styles.listRow, styles.promotedRow)}
        data-testid={`tournament-promo-${promo.id}`}
        onClick={open}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            open();
          }
        }}
      >
        <span />
        <span className={styles.listName}>
          <span className={styles.listTitle}>{promo.name}</span>
          <SitePlate url={promo.url}>
            <span className={styles.listSite}>{siteName(promo.url)}</span>
          </SitePlate>
        </span>
        <span className={styles.listEvents} />
        <span className={styles.listStart}>{dayText(promo.startsOn, promo.endsOn)}</span>
      </div>
    </li>
  );
};

/** A name is all a new tournament needs: the server's defaults do the rest, and it opens as a draft on Details. */
const CreateDialog = ({ open, onClose }: { open: boolean; onClose: () => void }) => {
  const navigate = useNavigate();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const create = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const made = await act(tournamentApi.create(name));
      setName("");
      onClose();
      navigate(`/main/tournaments/${made.code}?tab=details`);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={open} onClose={onClose} maxWidth="xs" fullWidth={true}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <DialogTitle>{Messages.createTitle()}</DialogTitle>
        <DialogContent>
          <TextField
            autoFocus={true}
            fullWidth={true}
            size="small"
            margin="dense"
            label={Messages.name()}
            value={name}
            error={error != null}
            helperText={error}
            inputProps={{ maxLength: 64, "data-testid": "tournament-create-name" }}
            onChange={(e) => setName(e.target.value)}
          />
        </DialogContent>
        <DialogActions>
          <Button color="secondary" onClick={onClose}>
            {Messages.cancel()}
          </Button>
          <Button color="primary" type="submit" disabled={busy || name.trim() === ""}>
            {Messages.create()}
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  );
};
