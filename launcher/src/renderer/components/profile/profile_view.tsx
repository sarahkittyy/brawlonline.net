import { MAX_BADGES } from "@common/badges";
import { countryName, SOCIAL_PLATFORMS } from "@common/profile";
import ContentCopyIcon from "@mui/icons-material/ContentCopy";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Popover from "@mui/material/Popover";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useState } from "react";

import { UnlinkDialog } from "@/components/connections/unlink_dialog";
import { Flag, NoFlag } from "@/components/flag/flag";
import { MainIcon, NameBadges } from "@/components/name_badges/name_badges";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { RankBadgeMessages } from "@/components/rank_badge/rank_badge.messages";
import { TwitchStreamPanel } from "@/components/twitch/twitch";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import { useStartggLink, useStartggLinkActions } from "@/lib/connections/use_startgg_link";
import { useDiscordLink, useDiscordLinkActions } from "@/lib/discord/use_discord_link";
import { formatPosition, formatRating, HIDDEN_RATING } from "@/lib/ranked_format";
import { useTwitchActions, useTwitchLink } from "@/lib/twitch/use_twitch";
import { validateDisplayName } from "@/lib/validate/validate";
import type {
  PlayerProfile,
  ProfileSocial,
  ProfileUpdate,
  SocialPlatform,
  TwitchStream,
} from "@/services/backend/types";

import { CharacterIcon, useHasStockIcons } from "./character_icon";
import { PeakRank } from "./peak_rank";
import { CountryPicker, MainsPicker } from "./pickers";
import { ProfileMessages as Messages } from "./profile.messages";
import styles from "./profile.module.css";
import { RankedGamePicks } from "./ranked_games";
import { SocialIcon } from "./social_icons";

/** Mains shown full size (32 px) up to this many, one row; more are half size in two even rows (18 a row at most). */
export const BIG_MAINS = 9;

/** What edit mode does with a change (the dialog's server calls); each rejects with the error when refused. */
export type ProfileEditing = {
  /** The display name, through the display-name rename path (the slur filter applies). */
  rename: (name: string) => Promise<void>;
  /** Mains, country or social media accounts. */
  save: (update: ProfileUpdate) => Promise<void>;
  /** Connect account glows: the last step of the Twitch hint (lib/twitch/use_twitch.ts). */
  twitchGlow?: boolean;
};

/**
 * Which game's Ranked a profile shows (docs/design/profiles.md §11): `selected` is the ladder `profile.ranked` is of,
 * and a game's icon asks for another with `onPick`. `loading`: the picked game's numbers are on their way (the last
 * game's show, faded).
 */
export type ProfileGames = { selected: string; onPick: (ladder: string) => void; loading?: boolean };

/**
 * A player's profile (docs/design/profiles.md): the badge, name, code and rank; mains and country; the Ranked numbers,
 * with the games' icons right of the record (§11: the badge, rank and numbers are the picked game's; in edit mode the
 * icons pick the game the profile shows first and the hover card shows); social media accounts; then the profile's
 * web page. The website's `/profile/<code>` page
 * (server/crates/accounts/src/profile.rs) shows the same fields in the same order; a field added to one goes in the
 * other. Mains, country and socials show only when set, except in edit mode (`editing`, the player's own profile),
 * where each has its editor.
 *
 * `actions` are the buttons under it (Message, Ignore user), none for the player's own profile.
 */
export const ProfileView = React.memo(function ProfileView({
  profile,
  actions,
  onCopyLink,
  onCopyText,
  editing = null,
  nameExtra,
  stream = null,
  games,
}: {
  /** The games' icons in the Ranked section; none: Project+'s numbers alone, without icons. */
  games?: ProfileGames;
  profile: PlayerProfile;
  actions?: React.ReactNode;
  /** After the name: the friend button (docs/design/friends.md). */
  nameExtra?: React.ReactNode;
  onCopyLink?: (link: string) => void;
  /** Copies a Discord username (it has no page to open). */
  onCopyText?: (text: string) => void;
  editing?: ProfileEditing | null;
  /** The player's Twitch stream while they're live (docs/design/twitch-live.md): under the mains, opens it. */
  stream?: TwitchStream | null;
}) {
  const r = profile.ranked;
  const mains = profile.mains ?? [];
  const country = profile.country ?? null;
  const socials = profile.socials ?? [];
  const placing = r.rank == null && r.setsPlayed > 0 && r.setsToPlace > 0;
  const standing = r.rank
    ? RankBadgeMessages.rankName(r.rank)
    : placing
    ? Messages.placing(r.setsToPlace)
    : Messages.notRanked();
  const position = formatPosition(r.position, r.rankedPlayers);
  const mainIcon = profile.mainIcon ?? null;
  const mainIconLabel = profile.mainIconLabel ?? null;
  const showMains = editing != null || mains.length > 0 || mainIcon != null;
  const primaryGame = profile.primaryGame ?? "";
  const pickGame = (ladder: string) => {
    games?.onPick(ladder);
    if (editing && ladder !== primaryGame) {
      void editing.save({ primaryGame: ladder }).catch(() => undefined);
    }
  };
  return (
    <div className={styles.profile} data-testid="profile-view">
      <div className={styles.who} data-tier={r.rank?.tier ?? "none"}>
        {(r.rank || placing) && (
          <div className={styles.badge}>
            <RankBadge rank={r.rank} setsToPlace={placing ? r.setsToPlace : 0} size="large" />
          </div>
        )}
        <div className={styles.names}>
          <div className={styles.nameRow}>
            {!editing && (
              <NameBadges
                badges={profile.badges}
                place="profile"
                size={22}
                max={MAX_BADGES}
                className={styles.badges}
              />
            )}
            {editing ? (
              <NameInput name={profile.displayName} onRename={editing.rename} />
            ) : (
              <div className={styles.name} data-testid="profile-name">
                {profile.displayName}
              </div>
            )}
            {nameExtra && !editing && <span className={styles.nameExtra}>{nameExtra}</span>}
          </div>
          {profile.connectCode && <div className={styles.code}>{profile.connectCode}</div>}
          {(country || editing) && (
            <CountryRow country={country} editing={editing} show={profile.showCountry ?? true} />
          )}
          <div className={styles.standing} data-testid="profile-standing">
            {standing}
            <PeakRank ranked={r} />
          </div>
        </div>
      </div>

      {showMains && (
        <div className={styles.about}>
          <MainsRow
            mains={mains}
            mainIcon={mainIcon}
            mainIconLabel={mainIconLabel}
            editing={editing}
            show={profile.showMain ?? true}
          />
        </div>
      )}

      {stream && (
        <div className={styles.stream}>
          <TwitchStreamPanel stream={stream} size="big" />
        </div>
      )}

      <div className={styles.section}>
        <div className={styles.sectionTitle}>{Messages.ranked()}</div>
        <div className={clsx(styles.statsGrid, games && styles.withGames, games?.loading && styles.statsLoading)}>
          <dl className={styles.stats}>
            {(r.rating != null || r.setsPlayed > 0) && (
              <Stat label={Messages.rating()} value={r.rating != null ? formatRating(r.rating) : HIDDEN_RATING} />
            )}
            {position && <Stat label={Messages.leaderboard()} value={position} />}
            <Stat label={Messages.setsPlayed()} value={String(r.setsPlayed)} />
            {r.setsPlayed > 0 && (
              <Stat label={Messages.record()} value={Messages.recordValue(r.wins, r.losses)} record={true} />
            )}
          </dl>
          {games && (
            <RankedGamePicks
              selected={games.selected}
              primary={primaryGame}
              editing={editing != null}
              onPick={pickGame}
            />
          )}
        </div>
      </div>

      {(editing || socials.length > 0) && (
        <div className={styles.section}>
          <div className={styles.sectionTitle}>{Messages.socials()}</div>
          {editing ? (
            <SocialsEditor socials={socials} save={editing.save} twitchGlow={editing.twitchGlow ?? false} />
          ) : (
            <SocialsRow socials={socials} onCopyText={onCopyText} />
          )}
        </div>
      )}

      {(actions || profile.link) && (
        <div className={styles.footer}>
          <div className={styles.actions}>{actions}</div>
          {profile.link && <WebLink link={profile.link} onCopy={onCopyLink} />}
        </div>
      )}
    </div>
  );
});

const Stat = ({ label, value, record = false }: { label: string; value: string; record?: boolean }) => (
  <div className={record ? styles.recordStat : undefined}>
    <dt>{label}</dt>
    <dd>{value}</dd>
  </div>
);

/** The name as a text box (edit mode): Enter or leaving it renames, Escape puts it back. */
const NameInput = ({ name, onRename }: { name: string; onRename: (name: string) => Promise<void> }) => {
  const [value, setValue] = useState(name);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setValue(name), [name]);
  const commit = () => {
    const next = value.trim();
    if (next === name) {
      setValue(name);
      setProblem(null);
      return;
    }
    const valid = validateDisplayName(next);
    if (valid !== true) {
      setProblem(valid);
      return;
    }
    setProblem(null);
    onRename(next).catch(() => setValue(name));
  };
  return (
    <div>
      <input
        className={clsx(styles.name, styles.nameInput, problem && styles.invalid)}
        value={value}
        maxLength={15}
        aria-label={Messages.displayName()}
        spellCheck={false}
        data-testid="profile-name-input"
        onChange={(e) => setValue(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.currentTarget.blur();
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setValue(name);
            setProblem(null);
          }
        }}
      />
      {problem && <div className={styles.problem}>{problem}</div>}
    </div>
  );
};

/** A small pencil that opens an editor. */
const EditButton = ({ label, onClick }: { label: string; onClick: (el: HTMLElement) => void }) => (
  <Tooltip title={label}>
    <IconButton size="small" className={styles.pencil} aria-label={label} onClick={(e) => onClick(e.currentTarget)}>
      <EditOutlinedIcon sx={{ fontSize: 16 }} />
    </IconButton>
  </Tooltip>
);

/**
 * "Mains:" and the mains, the primary first: up to BIG_MAINS stock icons full size in a row, more at half size in
 * two rows; name tags (wrapping) without a disc. Edit mode: a pencil before "Mains:" opens the picker.
 *
 * `mainIcon`: the icon an admin set in place of the primary (docs/design/profiles.md §10) is the primary, first, and
 * the player's own mains follow it; the picker still edits only those (the admin's icon stays, in edit mode too).
 */
const MainsRow = ({
  mains,
  mainIcon,
  mainIconLabel,
  editing,
  show,
}: {
  mains: string[];
  mainIcon: string | null;
  /** Its hover text: "<label> (primary)", as a stock primary's "Fox (primary)". */
  mainIconLabel: string | null;
  editing: ProfileEditing | null;
  show: boolean;
}) => {
  const icons = useHasStockIcons();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const count = mains.length + (mainIcon ? 1 : 0);
  const small = count > BIG_MAINS;
  return (
    <>
      <div className={styles.row} data-testid="profile-mains">
        {editing && <EditButton label={Messages.editMains()} onClick={setAnchor} />}
        <span className={styles.label}>{Messages.mains()}</span>
        {count === 0 ? (
          <span className={styles.none}>{Messages.none()}</span>
        ) : (
          <div
            className={clsx(icons ? styles.mainIcons : styles.mainTags, small && styles.small)}
            // Half size: two even rows (10 mains are two rows of 5).
            style={icons && small ? { gridTemplateColumns: `repeat(${Math.ceil(count / 2)}, 16px)` } : undefined}
          >
            {mainIcon && (
              <MainIcon
                icon={mainIcon}
                label={mainIconLabel ? `${mainIconLabel} (primary)` : null}
                size={small ? 16 : 32}
              />
            )}
            {mains.map((m, i) => (
              <CharacterIcon
                key={m}
                character={m}
                size={small ? 16 : 32}
                primary={i === 0 && !mainIcon}
                forceTag={!icons}
              />
            ))}
          </div>
        )}
        {editing && (
          <Popover
            open={anchor != null}
            anchorEl={anchor}
            onClose={() => setAnchor(null)}
            anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
          >
            <MainsPicker
              initial={mains}
              onDone={(next) => {
                setAnchor(null);
                if (next.join() !== mains.join()) {
                  void editing.save({ mains: next }).catch(() => undefined);
                }
              }}
            />
          </Popover>
        )}
      </div>
      {editing && (
        <ShowNextToName
          checked={show}
          testId="show-main"
          onChange={(v) => void editing.save({ showMain: v }).catch(() => undefined)}
        />
      )}
    </>
  );
};

/** Edit mode: whether the flag or the primary main shows beside the player's name around the launcher. */
const ShowNextToName = ({
  checked,
  onChange,
  testId,
}: {
  checked: boolean;
  onChange: (show: boolean) => void;
  testId: string;
}) => (
  <label className={styles.showToggle}>
    <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} data-testid={testId} />
    {Messages.showNextToName()}
  </label>
);

/**
 * The flag and the country's name, under the code. Edit mode: the flag (dashed without one), the name and a pencil, one
 * button, open the picker; "Show next to name" beside it.
 */
const CountryRow = ({
  country,
  editing,
  show,
}: {
  country: string | null;
  editing: ProfileEditing | null;
  show: boolean;
}) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const name = country ? countryName(country) ?? country : null;
  const flag = country ? <Flag code={country} height={15} title={name ?? undefined} /> : <NoFlag height={15} />;
  return (
    <div className={styles.countryRow} data-testid="profile-country">
      {editing ? (
        <button
          type="button"
          className={styles.countryButton}
          aria-label={Messages.editCountry()}
          title={Messages.editCountry()}
          onClick={(e) => setAnchor(e.currentTarget)}
        >
          {flag}
          {name && <span>{name}</span>}
          <EditOutlinedIcon sx={{ fontSize: 16 }} />
        </button>
      ) : (
        <span className={styles.country}>
          {flag}
          <span>{name}</span>
        </span>
      )}
      {editing && (
        <Popover
          open={anchor != null}
          anchorEl={anchor}
          onClose={() => setAnchor(null)}
          anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
        >
          <CountryPicker
            current={country}
            onPick={(code) => {
              setAnchor(null);
              if (code !== country) {
                void editing.save({ country: code }).catch(() => undefined);
              }
            }}
          />
        </Popover>
      )}
      {editing && country && (
        <ShowNextToName
          checked={show}
          testId="show-country"
          onChange={(v) => void editing.save({ showCountry: v }).catch(() => undefined)}
        />
      )}
    </div>
  );
};

/**
 * The social media accounts set, one logo each: a page opens in the browser; Discord's username is copied. One typed
 * before Discord could be connected is marked unverified in the tooltip.
 */
const SocialsRow = ({ socials, onCopyText }: { socials: ProfileSocial[]; onCopyText?: (text: string) => void }) => (
  <div className={styles.socials} data-testid="profile-socials">
    {socials.map((s) => {
      const name = SOCIAL_PLATFORMS.find((p) => p.platform === s.platform)?.name ?? s.platform;
      const label = `${name}: ${s.display}${s.unverified ? ` ${Messages.unverified()}` : ""}`;
      return (
        <Tooltip key={s.platform} title={s.url ? label : `${label} · ${Messages.clickToCopy()}`}>
          <IconButton
            size="small"
            aria-label={label}
            className={styles.socialButton}
            onClick={() => {
              if (s.url) {
                window.launcher.shell.openExternal(s.url).catch(() => undefined);
              } else {
                onCopyText?.(s.handle);
              }
            }}
          >
            <SocialIcon platform={s.platform} size={20} />
          </IconButton>
        </Tooltip>
      );
    })}
  </div>
);

/**
 * Edit mode: each platform's logo and a text box (username, @username or link); leaving it or Enter saves it, blank
 * removes it. Twitch, Discord and start.gg are connected, never typed (docs/design/twitch-live.md, coins-backend.md,
 * tournaments.md §21): anyone could type anyone's.
 */
const SocialsEditor = ({
  socials,
  save,
  twitchGlow,
}: {
  socials: ProfileSocial[];
  save: (update: ProfileUpdate) => Promise<void>;
  twitchGlow: boolean;
}) => (
  <div className={styles.socialsEditor} data-testid="profile-socials-editor">
    {SOCIAL_PLATFORMS.map(({ platform, name, placeholder }) =>
      platform === "twitch" ? (
        <TwitchField key={platform} name={name} glow={twitchGlow} />
      ) : platform === "discord" ? (
        <DiscordField key={platform} name={name} />
      ) : platform === "startgg" ? (
        <StartggField key={platform} name={name} />
      ) : (
        <SocialField
          key={platform}
          platform={platform}
          name={name}
          placeholder={placeholder}
          value={socials.find((s) => s.platform === platform)?.handle ?? ""}
          save={save}
        />
      ),
    )}
  </div>
);

const SocialField = ({
  platform,
  name,
  placeholder,
  value,
  save,
}: {
  platform: SocialPlatform;
  name: string;
  placeholder: string;
  value: string;
  save: (update: ProfileUpdate) => Promise<void>;
}) => {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const commit = () => {
    if (text.trim() === value) {
      setText(value);
      return;
    }
    save({ socials: { [platform]: text.trim() || null } }).catch(() => setText(value));
  };
  return (
    <label className={styles.socialField} title={name}>
      <SocialIcon platform={platform} size={18} />
      <input
        className={styles.socialInput}
        value={text}
        placeholder={placeholder}
        aria-label={name}
        spellCheck={false}
        data-testid={`social-input-${platform}`}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.currentTarget.blur();
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setText(value);
          }
        }}
      />
    </label>
  );
};

/**
 * Edit mode's row of an account that is connected, in the other rows' shape (the logo, then a box as wide as their text
 * boxes): Connect account, which opens the platform's sign-in, or the connected account with Disconnect.
 */
const ConnectField = ({
  platform,
  name,
  linked,
  actions,
  glow = false,
}: {
  platform: SocialPlatform;
  name: string;
  /** The connected account's name, null for none. */
  linked: string | null;
  actions: { connect: () => Promise<void>; disconnect: () => Promise<void>; waiting: boolean };
  glow?: boolean;
}) => (
  <div className={styles.socialField} title={name}>
    <SocialIcon platform={platform} size={18} />
    {linked != null ? (
      <div className={clsx(styles.socialInput, styles.socialLinked)} data-testid={`${platform}-connected`}>
        <span className={styles.socialLinkedName}>{linked}</span>
        <button type="button" className={styles.socialBoxAction} onClick={() => void actions.disconnect()}>
          {TwitchMessages.disconnect()}
        </button>
      </div>
    ) : (
      <button
        type="button"
        className={clsx(styles.socialInput, styles.socialConnect, glow && styles.socialConnectGlow)}
        onClick={() => void actions.connect()}
        disabled={actions.waiting}
        data-testid={`${platform}-connect`}
      >
        {actions.waiting && <CircularProgress size={11} color="inherit" />}
        {TwitchMessages.connectAccount()}
      </button>
    )}
  </div>
);

/** Edit mode's Twitch row. No row while the server can't connect one. */
const TwitchField = ({ name, glow }: { name: string; glow: boolean }) => {
  const link = useTwitchLink();
  const actions = useTwitchActions();
  return link?.available ? (
    <ConnectField platform="twitch" name={name} linked={link.linked?.login ?? null} actions={actions} glow={glow} />
  ) : null;
};

/**
 * Edit mode's Discord row, as Twitch's. A username typed before Discord could be connected stays on the profile until
 * the player connects.
 */
const DiscordField = ({ name }: { name: string }) => {
  const link = useDiscordLink();
  const actions = useDiscordLinkActions();
  return link?.available ? (
    <ConnectField platform="discord" name={name} linked={link.linked?.username ?? null} actions={actions} />
  ) : null;
};

/** Edit mode's start.gg row, as Twitch's; Disconnect asks first, since tournaments run on the link. */
const StartggField = ({ name }: { name: string }) => {
  const link = useStartggLink();
  const { connect, disconnect, waiting } = useStartggLinkActions();
  const [asking, setAsking] = useState(false);
  if (!link || !(link.available || link.linked)) {
    return null;
  }
  return (
    <>
      <ConnectField
        platform="startgg"
        name={name}
        linked={link.linked ? link.linked.name || link.linked.id : null}
        actions={{ connect, disconnect: async () => setAsking(true), waiting }}
      />
      <UnlinkDialog platform={asking ? "startgg" : null} onClose={() => setAsking(false)} unlink={disconnect} />
    </>
  );
};

/** The profile's web page: its address (opens in the browser) and a copy button. */
const WebLink = ({ link, onCopy }: { link: string; onCopy?: (link: string) => void }) => {
  const shown = link.replace(/^https?:\/\//, "");
  return (
    <div className={styles.webLink}>
      <Tooltip title={Messages.openInBrowser()}>
        <a
          href={link}
          onClick={(e) => {
            e.preventDefault();
            window.launcher.shell.openExternal(link).catch(() => undefined);
          }}
        >
          {shown}
          <OpenInNewIcon sx={{ fontSize: 13, marginLeft: "4px", verticalAlign: "-2px" }} />
        </a>
      </Tooltip>
      {onCopy && (
        <Tooltip title={Messages.copyLink()}>
          <IconButton size="small" aria-label={Messages.copyLink()} onClick={() => onCopy(link)}>
            <ContentCopyIcon sx={{ fontSize: 15 }} />
          </IconButton>
        </Tooltip>
      )}
    </div>
  );
};
