import type {
  EventPlatform,
  PlatformName,
  PlatformPerson,
  Tournament,
  TournamentEvent,
} from "@accounts/tournament_types";
import ContentCopyRoundedIcon from "@mui/icons-material/ContentCopyRounded";
import InfoOutlinedIcon from "@mui/icons-material/InfoOutlined";
import LinkOffRoundedIcon from "@mui/icons-material/LinkOffRounded";
import LinkRoundedIcon from "@mui/icons-material/LinkRounded";
import OpenInNewRoundedIcon from "@mui/icons-material/OpenInNewRounded";
import PanToolAltOutlinedIcon from "@mui/icons-material/PanToolAltOutlined";
import RefreshRoundedIcon from "@mui/icons-material/RefreshRounded";
import WarningAmberRoundedIcon from "@mui/icons-material/WarningAmberRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useState } from "react";

import { ConnectionsMessages as Messages } from "@/components/connections/connections.messages";
import styles from "@/components/connections/connections.module.css";
import { platformName, useConnections } from "@/lib/connections/use_connections";
import { useAccount } from "@/lib/hooks/use_account";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import { useToasts } from "@/lib/hooks/use_toasts";
import { errorText, tournamentApi } from "@/lib/tournaments/api";
import { setLetter } from "@/lib/tournaments/bracket_layout";
import { act } from "@/lib/tournaments/use_tournaments";

import { PlayerPicker } from "./player_picker";
import type { EventContext } from "./shared";
import { setRoundName } from "./shared";
import { TournamentsMessages } from "./tournaments.messages";

export const openOutside = (url: string) => void window.launcher.shell.openExternal(url);

/** No platform to link (one array, so a store read before the links arrive is the same each time: a new one made
 * the read look changed on every render, and React gave up after a reload, "Maximum update depth exceeded"). */
const NO_PLATFORMS: PlatformName[] = [];

/** Where Settings > Connections is. */
export const CONNECTIONS_PATH = "/settings/connections";

/**
 * The platform a tournament is played from, as a small plate with its name (docs/design/tournaments.md §21: "if a
 * tournament on the launcher requires either start.gg or parry.gg (never both), that's obvious"). With an address
 * it opens the tournament's page there.
 */
export const PlatformPlate = ({ platform, url }: { platform: PlatformName; url?: string }) => {
  const name = platformName(platform);
  if (!url) {
    return (
      <span className={styles.platform} data-testid={`platform-${platform}`}>
        {name}
      </span>
    );
  }
  return (
    <Tooltip title={url} placement="top" disableInteractive={true}>
      <button
        type="button"
        className={styles.platform}
        data-testid={`platform-${platform}`}
        onClick={(e) => {
          e.stopPropagation();
          openOutside(url);
        }}
      >
        {name}
        <OpenInNewRoundedIcon style={{ fontSize: 12 }} />
      </button>
    </Tooltip>
  );
};

/** The site of a tournament held elsewhere, in the platforms' plate: a label, as its whole row is the link. */
export const SitePlate = ({ url, children }: { url: string; children: React.ReactNode }) => (
  <Tooltip title={url} placement="top" disableInteractive={true}>
    <span className={styles.platform}>
      {children}
      <OpenInNewRoundedIcon style={{ fontSize: 12 }} />
    </span>
  </Tooltip>
);

/** The red broken chain of someone who is not linked, or the green whole one. */
export const ChainIcon = ({ linked, size = 16 }: { linked: boolean; size?: number }) =>
  linked ? (
    <LinkRoundedIcon className={styles.fine} style={{ fontSize: size }} aria-label={Messages.linked()} />
  ) : (
    <LinkOffRoundedIcon className={styles.broken} style={{ fontSize: size }} aria-label={Messages.notLinked()} />
  );

/**
 * Over the Tournaments list: who you are and which accounts you have linked ("info at the top about your name and
 * what accounts you have linked"). Each opens Settings > Connections.
 */
export const YourLinks = React.memo(function YourLinks() {
  const user = useAccount((s) => s.user);
  const code = useAccount((s) => s.userData?.playKey?.connectCode);
  const links = useConnections((s) => s.links);
  const { open } = useSettingsModal();
  if (!user || links == null) {
    return null;
  }
  return (
    <div className={styles.you} data-testid="your-links">
      <span>
        <span className={styles.youName}>{user.displayName}</span> {code}
      </span>
      {(["startgg", "parry"] as const).map((platform) => {
        const link = links.links.find((l) => l.platform === platform);
        return (
          <button
            key={platform}
            type="button"
            className={styles.youLink}
            data-testid={`your-link-${platform}`}
            onClick={() => open(CONNECTIONS_PATH)}
          >
            <span className={styles.platform}>{platformName(platform)}</span>
            <ChainIcon linked={link != null} size={15} />
            {link && <span>{link.name || link.id}</span>}
          </button>
        );
      })}
    </div>
  );
});

/**
 * A linked tournament's own line, under its facts: its platform, and where the player stands with it. Signed up
 * there and linked: who they are. A request from here waiting: View. Not linked: the red chain, and for start.gg
 * the Link button, for parry.gg how it is linked. And a way to read the platform now, for someone who just signed
 * up there.
 */
export const PlatformLine = ({ tournament, uid }: { tournament: Tournament; uid: string | undefined }) => {
  const platform = tournament.platform;
  const ask = useConnections((s) => s.ask);
  const linkStartgg = useConnections((s) => s.linkStartgg);
  const available = useConnections((s) => s.links?.available ?? NO_PLATFORMS);
  const { showError } = useToasts();
  const [busy, setBusy] = useState(false);
  if (!platform) {
    return null;
  }
  const you = uid ? platform.you : undefined;
  const mine = you?.entrant != null ? platform.people.find((p) => p.id === you.entrant) : undefined;
  const run = async (what: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await what();
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={styles.line} data-testid="platform-line">
      <PlatformPlate platform={platform.platform} url={platform.url} />
      {you && mine && (
        <span className={styles.lineState} data-testid="platform-you-linked">
          <ChainIcon linked={true} />
          {mine.name}
        </span>
      )}
      {you && !mine && you.request != null && (
        <button
          type="button"
          className={clsx(styles.filled, styles.small)}
          data-testid="platform-view-request"
          onClick={() => ask(you.request)}
        >
          {Messages.view()}
        </button>
      )}
      {you && !mine && you.request == null && !you.linked && (
        <>
          <span className={styles.lineState} data-testid="platform-you-unlinked">
            <ChainIcon linked={false} />
            {Messages.notLinked()}
          </span>
          {platform.platform === "startgg" ? (
            available.includes("startgg") && (
              <button
                type="button"
                className={clsx(styles.filled, styles.small)}
                disabled={busy}
                data-testid="platform-link-startgg"
                onClick={() => void run(() => linkStartgg())}
              >
                {Messages.link()}
              </button>
            )
          ) : (
            <Tooltip title={Messages.linkParryHow()} placement="top" disableInteractive={true}>
              <span className={clsx(styles.quiet, styles.small)}>
                {Messages.link()}
                <InfoOutlinedIcon style={{ fontSize: 14 }} />
              </span>
            </Tooltip>
          )}
        </>
      )}
      {uid && (
        <Tooltip title={Messages.checkNow()} placement="top" disableInteractive={true}>
          <span>
            <IconButton
              size="small"
              aria-label={Messages.checkNow()}
              disabled={busy}
              data-testid="platform-check"
              onClick={() => void run(() => act(tournamentApi.checkPlatform(tournament.code)))}
            >
              <RefreshRoundedIcon style={{ fontSize: 16 }} />
            </IconButton>
          </span>
        </Tooltip>
      )}
    </div>
  );
};

/** What the staff read beside someone who is not an account yet. */
function stateWord(person: PlatformPerson): string {
  switch (person.state) {
    case "asked":
      return Messages.stateAsked();
    case "declined":
      return Messages.stateDeclined();
    case "conflict":
      return Messages.stateConflict();
    case "beta":
      return Messages.stateBeta();
    case "typo":
      return Messages.stateTypo();
    case "name":
      return Messages.stateName();
    default:
      return Messages.notLinked();
  }
}

/**
 * Who signed up on the platform, a row each: the chain (whole and green for someone who is an account here, broken
 * and red for someone who is not), their name there, and the account. The staff also see what was typed for the
 * connect code and whom it asked, and say by hand which account someone is, for this tournament.
 */
export const PlatformPeople = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, uid } = ctx;
  const platform = tournament.platform;
  const openProfile = useProfileView((s) => s.open);
  const [matching, setMatching] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  if (!platform) {
    return null;
  }
  const staff = ctx.canModerate;
  const match = async (id: string, player: string | null) => {
    setBusy(true);
    setError(undefined);
    try {
      await act(tournamentApi.matchPerson(tournament.code, id, player));
      setMatching(null);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      {error && <p className={styles.error}>{error}</p>}
      <ul className={styles.people} data-testid="platform-people">
        {platform.people.map((person) => {
          const account = person.person;
          const typed = staff && person.typed ? <span className={styles.typed}>{person.typed}</span> : null;
          return (
            <React.Fragment key={person.id}>
              <li
                className={clsx(styles.person, account?.uid === uid && styles.own)}
                data-testid={`platform-person-${person.id}`}
                data-state={person.state}
              >
                <ChainIcon linked={account != null} />
                <span className={styles.personName} title={person.name}>
                  {person.name}
                </span>
                <span className={styles.personAccount}>
                  {account ? (
                    <>
                      <button
                        type="button"
                        className={clsx(styles.textButton, styles.accountName)}
                        style={{ textDecoration: "none" }}
                        onClick={() =>
                          openProfile({
                            uid: account.uid,
                            displayName: account.displayName,
                            connectCode: account.connectCode ?? undefined,
                          })
                        }
                      >
                        {account.displayName}
                      </button>
                      <span>{account.connectCode}</span>
                      {person.state === "matched" && (
                        <Tooltip title={Messages.stateMatched()} placement="top" disableInteractive={true}>
                          <PanToolAltOutlinedIcon style={{ fontSize: 15 }} aria-label={Messages.stateMatched()} />
                        </Tooltip>
                      )}
                    </>
                  ) : (
                    <>
                      {/* (Why someone is not linked is the staff’s to read.) */}
                      <span>{staff || person.state === "name" ? stateWord(person) : Messages.notLinked()}</span>
                      {staff && person.asked && <span>{person.asked.displayName}</span>}
                      {typed}
                    </>
                  )}
                </span>
                <span>
                  {staff &&
                    (person.state === "matched" ? (
                      <button
                        type="button"
                        className={clsx(styles.outlined, styles.small)}
                        disabled={busy}
                        onClick={() => void match(person.id, null)}
                      >
                        {Messages.unmatch()}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className={clsx(styles.outlined, styles.small)}
                        disabled={busy}
                        data-testid={`platform-match-${person.id}`}
                        onClick={() => setMatching(matching === person.id ? null : person.id)}
                      >
                        {matching === person.id ? Messages.cancel() : Messages.match()}
                      </button>
                    ))}
                </span>
              </li>
              {matching === person.id && (
                <li className={styles.picker}>
                  <PlayerPicker
                    placeholder={`${Messages.match()}: ${person.name}`}
                    disabled={busy}
                    testId="platform-match-picker"
                    onPick={(picked) => void match(person.id, picked.uid)}
                  />
                </li>
              )}
            </React.Fragment>
          );
        })}
      </ul>
    </>
  );
};

/**
 * What a linked event's link says is wrong, in the words the tournament's alerts already have; `shape` (a bracket
 * that cannot be run here) is the server's own words for it. Null while it works.
 */
export function eventProblemText(link: EventPlatform, platform: PlatformName): string | null {
  const name = platformName(platform);
  switch (link.problem ?? (link.down ? "down" : "")) {
    case "":
      return null;
    case "token":
      return Messages.alertToken();
    case "key":
      return Messages.alertKey();
    case "bot":
      return Messages.alertBot();
    case "missing":
      return Messages.alertMissing(name);
    case "shape":
      return link.detail || Messages.alertMissing(name);
    default:
      return Messages.alertDown(name);
  }
}

/** A linked event's rows in the staff's alerts: what is wrong with its link, then each write the platform refused. */
function eventAlertCount(event: TournamentEvent): number {
  const link = event.platform;
  if (!link) {
    return 0;
  }
  return (link.problem ? 1 : 0) + (link.writes?.length ?? 0);
}

/** How many alerts a linked tournament has for its staff (the Staff tab's badge counts them). */
export function platformAlertCount(tournament: Tournament): number {
  const events = tournament.events.reduce((n, event) => n + eventAlertCount(event), 0);
  return (tournament.platform?.alerts?.length ?? 0) + events;
}

/**
 * A linked event's own line, beside its facts: the platform's plate, which opens the event there, and, when the
 * platform cannot be reached, so (decision 74: what is done there is one click away). Its staff read what is wrong.
 */
export const EventPlatformLine = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, event } = ctx;
  const link = event.platform;
  const platform = tournament.platform?.platform;
  if (!link || !platform) {
    return null;
  }
  const problem = link.down || ctx.role ? eventProblemText(link, platform) : null;
  return (
    <span className={styles.line} data-testid={`event-platform-${event.event}`}>
      <PlatformPlate platform={platform} url={link.url} />
      {problem && (
        <span className={styles.lineState} data-testid="event-platform-problem">
          <WarningAmberRoundedIcon className={styles.broken} style={{ fontSize: 16 }} />
          {problem}
        </span>
      )}
    </span>
  );
};

/**
 * Details, for the admins of a linked tournament: which of its events there this event is played from. Picked by
 * itself when each side has one; only while the event has not started here.
 */
export const EventPlatformSetting = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, event } = ctx;
  const events = tournament.platform?.events ?? [];
  const now = event.platform?.event ?? "";
  const [picked, setPicked] = useState(now);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  useEffect(() => setPicked(now), [tournament.code, event.event, now]);
  if (!tournament.platform || !ctx.canAdmin || event.bracket != null) {
    return null;
  }
  const save = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await act(tournamentApi.linkEvent(tournament.code, event.event, picked || null));
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  const options: [string, string][] = [["", Messages.none()], ...events.map((e): [string, string] => [e.slug, e.name])];
  if (now && !events.some((e) => e.slug === now)) {
    options.push([now, event.platform?.name || now]);
  }
  return (
    <div className={styles.setting} data-testid="event-platform-setting">
      <span className={styles.settingLabel}>
        {Messages.playedFrom()}: {event.name}
      </span>
      <span className={styles.seg}>
        {options.map(([value, label]) => (
          <button
            key={value || "none"}
            type="button"
            aria-pressed={picked === value}
            data-testid={`event-platform-pick-${value || "none"}`}
            onClick={() => setPicked(value)}
          >
            {label}
          </button>
        ))}
      </span>
      {picked !== now && (
        <button
          type="button"
          className={clsx(styles.filled, styles.small)}
          disabled={busy}
          data-testid="event-platform-save"
          onClick={() => void save()}
        >
          {Messages.save()}
        </button>
      )}
      {error && <p className={styles.error}>{error}</p>}
    </div>
  );
};

/**
 * The staff's alerts, at the top of their tab: what is still to set up on the platform for this to work ("things
 * that are misconfigured"), with a button where the launcher can do it for them, and for a start.gg tournament the
 * words to put in its sign-up with the address players link at.
 */
export const PlatformAlerts = ({ ctx }: { ctx: EventContext }) => {
  const { tournament } = ctx;
  const platform = tournament.platform;
  const linkStartgg = useConnections((s) => s.linkStartgg);
  const { showError, showSuccess } = useToasts();
  const [busy, setBusy] = useState(false);
  const [website, setWebsite] = useState("");
  useEffect(() => {
    void window.launcher.accounts.getServiceUrls().then((urls) => setWebsite(urls.website));
  }, []);
  if (!platform) {
    return null;
  }
  const name = platformName(platform.platform);
  const run = async (what: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await what();
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
    }
  };
  const button = (label: string, onClick: () => void, testId: string) => (
    <button
      type="button"
      className={clsx(styles.filled, styles.small)}
      disabled={busy}
      data-testid={testId}
      onClick={onClick}
    >
      {label}
    </button>
  );
  const linkAddress = `${website}/link`;
  const registration = `${Messages.registrationText()} ${linkAddress}`;
  return (
    <ul className={styles.alerts} data-testid="platform-alerts">
      {(platform.alerts ?? []).map((alert) => {
        let text: string;
        let action: React.ReactNode = null;
        switch (alert.kind) {
          case "bot":
            text = Messages.alertBot();
            break;
          case "question":
            text = Messages.alertQuestion();
            action =
              ctx.canAdmin && alert.fix
                ? button(
                    Messages.add(),
                    () => void run(() => act(tournamentApi.fixPlatform(tournament.code, "question"))),
                    "platform-fix-question",
                  )
                : null;
            break;
          case "token":
            text = Messages.alertToken();
            action =
              ctx.role === "owner"
                ? button(Messages.link(), () => void run(() => linkStartgg(true)), "platform-link-to")
                : null;
            break;
          case "key":
            text = Messages.alertKey();
            break;
          case "missing":
            text = Messages.alertMissing(name);
            break;
          default:
            text = Messages.alertDown(name);
        }
        return (
          <li key={alert.kind} className={styles.alert} data-testid={`platform-alert-${alert.kind}`}>
            <WarningAmberRoundedIcon className={styles.broken} style={{ fontSize: 18 }} />
            <span>{text}</span>
            {action}
          </li>
        );
      })}
      {tournament.events.map((event) => {
        const link = event.platform;
        const problem = link?.problem ? eventProblemText(link, platform.platform) : null;
        return (
          <React.Fragment key={`event-${event.event}`}>
            {problem && (
              <li className={styles.alert} data-testid={`event-alert-${event.event}`}>
                <WarningAmberRoundedIcon className={styles.broken} style={{ fontSize: 18 }} />
                <span>
                  {tournament.events.length > 1 ? `${event.name}: ` : ""}
                  {problem}
                </span>
              </li>
            )}
            {(link?.writes ?? []).map((write, i) => {
              const set = event.bracket?.sets.find((s) => s.id === write.set);
              return (
                <li key={`${write.set}-${i}`} className={styles.alert} data-testid={`event-write-${event.event}-${i}`}>
                  <WarningAmberRoundedIcon className={styles.broken} style={{ fontSize: 18 }} />
                  <span>
                    {set ? `${setLetter(set.id)} ${setRoundName(event, set)}: ` : ""}
                    {write.error}
                  </span>
                  {set && event.event === ctx.event.event && (
                    <button
                      type="button"
                      className={clsx(styles.outlined, styles.small)}
                      onClick={() => ctx.openSet(set.id)}
                    >
                      {Messages.open()}
                    </button>
                  )}
                </li>
              );
            })}
          </React.Fragment>
        );
      })}
      {platform.platform === "startgg" && website && (
        <li className={clsx(styles.alert, styles.note)} data-testid="platform-registration-text">
          <span className={styles.noteText}>
            <span>{Messages.registrationText()}</span>
            <span>{linkAddress}</span>
          </span>
          <Tooltip title={TournamentsMessages.copyLink()} placement="top" disableInteractive={true}>
            <IconButton
              size="small"
              aria-label={TournamentsMessages.copyLink()}
              onClick={() =>
                void navigator.clipboard
                  .writeText(registration)
                  .then(() => showSuccess(TournamentsMessages.linkCopied()))
              }
            >
              <ContentCopyRoundedIcon style={{ fontSize: 16 }} />
            </IconButton>
          </Tooltip>
        </li>
      )}
    </ul>
  );
};

/**
 * Details, for the tournament's admins: which tournament on start.gg or parry.gg this one is played from, by its
 * address there, or none.
 */
export const PlatformSetting = ({ ctx }: { ctx: EventContext }) => {
  const { tournament } = ctx;
  const now = tournament.platform ?? null;
  const [platform, setPlatform] = useState<PlatformName | null>(now?.platform ?? null);
  const [address, setAddress] = useState(now?.url ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  useEffect(() => {
    setPlatform(now?.platform ?? null);
    setAddress(now?.url ?? "");
  }, [tournament.code, now?.platform, now?.url]);
  const changed = platform !== (now?.platform ?? null) || (platform != null && address !== (now?.url ?? ""));
  const save = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await act(tournamentApi.setPlatform(tournament.code, platform, platform ? address : ""));
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  const options: [PlatformName | null, string][] = [
    [null, Messages.none()],
    ["startgg", "start.gg"],
    ["parry", "parry.gg"],
  ];
  return (
    <div className={styles.setting} data-testid="platform-setting">
      <span className={styles.settingLabel}>{Messages.playedFrom()}</span>
      <span className={styles.seg}>
        {options.map(([value, label]) => (
          <button
            key={label}
            type="button"
            aria-pressed={platform === value}
            data-testid={`platform-pick-${value ?? "none"}`}
            onClick={() => setPlatform(value)}
          >
            {label}
          </button>
        ))}
      </span>
      {platform && (
        <input
          className={styles.address}
          value={address}
          placeholder={platform === "parry" ? "https://parry.gg/…" : "https://www.start.gg/tournament/…"}
          aria-label={Messages.address()}
          maxLength={300}
          data-testid="platform-address"
          onChange={(e) => setAddress(e.target.value)}
        />
      )}
      {changed && (
        <button
          type="button"
          className={clsx(styles.filled, styles.small)}
          disabled={busy || (platform != null && address.trim() === "")}
          data-testid="platform-save"
          onClick={() => void save()}
        >
          {Messages.save()}
        </button>
      )}
      {error && <p className={styles.error}>{error}</p>}
    </div>
  );
};
