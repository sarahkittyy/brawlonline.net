import type { Entry, EntryMember, PlayerAction } from "@accounts/tournament_types";
import BlockRoundedIcon from "@mui/icons-material/BlockRounded";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import HowToRegOutlinedIcon from "@mui/icons-material/HowToRegOutlined";
import PanoramaFishEyeRoundedIcon from "@mui/icons-material/PanoramaFishEyeRounded";
import PersonRemoveOutlinedIcon from "@mui/icons-material/PersonRemoveOutlined";
import SwapHorizRoundedIcon from "@mui/icons-material/SwapHorizRounded";
import UndoRoundedIcon from "@mui/icons-material/UndoRounded";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useState } from "react";

import { useHasStockIcons } from "@/components/profile/character_icon";
import type { PlayerMenuTarget } from "@/components/social/player_menu";
import { PlayerMenu } from "@/components/social/player_menu";
import { useProfileView } from "@/lib/hooks/use_profile_view";
import { tournamentApi } from "@/lib/tournaments/api";
import { checkedIn } from "@/lib/tournaments/staff";
import { act } from "@/lib/tournaments/use_tournaments";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";

import type { Confirm } from "./confirm";
import { ConfirmPopup } from "./confirm";
import { PlatformPeople } from "./platform_bits";
import { PlayerPicker } from "./player_picker";
import { useAct } from "./set_panel";
import type { EventContext } from "./shared";
import { PlatformEntrant, toSocialPlayer } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * An event's entrants (docs/design/tournaments-ui.md §3.2): by seed once the bracket is everyone's, a team one row
 * with its first player in red and its second in blue, as teams are in the game; for a doubles event the players
 * without a partner under them (tournaments.md decision 53), where a player asks one and staff pair two. Staff's
 * acts on a player sit beside that player, in the player's colour. During check-in each player is marked as here or
 * not, with how many are.
 */
export const EntrantsTab = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, event, uid } = ctx;
  const { busy, error, run } = useAct();
  const openProfile = useProfileView((s) => s.open);
  const [menu, setMenu] = useState<PlayerMenuTarget | null>(null);
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [substituting, setSubstituting] = useState<string | null>(null);
  const [pairing, setPairing] = useState<string | null>(null);
  const hasStockIcons = useHasStockIcons();
  const started = event.state === "running" || event.state === "complete";
  const checking = event.state === "check-in";
  const [here, all] = checkedIn(event);
  const doubles = event.settings.players === 2;
  const whole = event.entries.filter((e) => e.whole);
  const alone = event.entries.filter((e) => !e.whole);
  const you = event.you;
  const mine = you?.entry != null ? event.entries.find((e) => e.id === you.entry) : undefined;
  const teamed = mine?.whole ?? false;
  // Seeds are everyone's once the bracket is (the start, or its staff publishing it); before that the staff's.
  const seedsShown = started || event.settings.bracketPublished === true || ctx.canModerate;

  const player = (target: string, action: PlayerAction) =>
    run(() => act(tournamentApi.player(tournament.code, event.event, target, action)));

  /** Staff's acts on one player, beside them. */
  const memberTools = (member: EntryMember) =>
    ctx.canAdmin && (
      <span className={styles.memberTools}>
        {checking && !member.checkedIn && (
          <Button
            size="small"
            color="inherit"
            variant="outlined"
            disabled={busy}
            className={clsx(styles.plainButton, styles.checkInButton)}
            data-testid={`check-in-${member.uid}`}
            onClick={() => void player(member.uid, { do: "check-in" })}
          >
            {Messages.checkInAct()}
          </Button>
        )}
        {event.state === "registration" && !member.checkedIn && (
          <Tool
            label={`${Messages.checkInAct()}: ${member.displayName}`}
            icon={<HowToRegOutlinedIcon />}
            disabled={busy}
            onClick={() => void player(member.uid, { do: "check-in" })}
          />
        )}
        <Tool
          label={`${Messages.substitute()}: ${member.displayName}`}
          icon={<SwapHorizRoundedIcon />}
          disabled={busy}
          onClick={() => setSubstituting(substituting === member.uid ? null : member.uid)}
        />
        {!started && (
          <Tool
            label={`${Messages.remove()}: ${member.displayName}`}
            icon={<PersonRemoveOutlinedIcon />}
            disabled={busy}
            onClick={() =>
              setConfirm({
                title: Messages.sure(`${Messages.remove()}: ${member.displayName}`),
                act: Messages.remove(),
                danger: true,
                go: () => void player(member.uid, { do: "leave" }),
              })
            }
          />
        )}
      </span>
    );

  const memberCell = (member: EntryMember, side?: 0 | 1) => (
    <span
      key={member.uid}
      className={styles.member}
      data-side={side}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenu({ player: toSocialPlayer(member), x: e.clientX, y: e.clientY });
      }}
    >
      {hasStockIcons && <MainSlot main={member.main} icon={member.mainIcon} iconLabel={member.mainIconLabel} />}
      <button
        type="button"
        className={styles.memberName}
        onClick={() =>
          openProfile({
            uid: member.uid,
            displayName: member.displayName,
            connectCode: member.connectCode ?? undefined,
          })
        }
      >
        {member.displayName}
      </button>
      <span className={styles.code}>{member.connectCode}</span>
      {!started && member.checkedIn && (
        <Tooltip title={Messages.checkedIn()} placement="top" disableInteractive={true}>
          <CheckRoundedIcon className={styles.ok} style={{ fontSize: 15 }} aria-label={Messages.checkedIn()} />
        </Tooltip>
      )}
      {checking && !member.checkedIn && (
        <Tooltip title={Messages.notCheckedIn()} placement="top" disableInteractive={true}>
          <PanoramaFishEyeRoundedIcon
            className={styles.quietIcon}
            style={{ fontSize: 15 }}
            aria-label={Messages.notCheckedIn()}
          />
        </Tooltip>
      )}
      {memberTools(member)}
    </span>
  );

  /** Staff's acts on the whole side. */
  const entryTools = (entry: Entry) => {
    const first = entry.members[0];
    if (!first || !ctx.canModerate || !started) {
      return null;
    }
    return (
      <span className={styles.rowTools}>
        {entry.out ? (
          <Tool
            label={Messages.putBack()}
            icon={<UndoRoundedIcon />}
            disabled={busy}
            onClick={() => void player(first.uid, { do: "reinstate" })}
          />
        ) : (
          <Tool
            label={Messages.dq()}
            icon={<BlockRoundedIcon />}
            disabled={busy}
            onClick={() =>
              setConfirm({
                title: Messages.sure(`${Messages.dq()}: ${entry.members.map((m) => m.displayName).join(" / ")}`),
                act: Messages.dq(),
                danger: true,
                go: () => void player(first.uid, { do: "disqualify" }),
              })
            }
          />
        )}
      </span>
    );
  };

  /** The player to put in another's place: picked from the launcher's player search. */
  const substituteRow = (entry: Entry) =>
    entry.members.some((m) => m.uid === substituting) && (
      <li key={`${entry.id}-substitute`} className={styles.pickerRow}>
        <PlayerPicker
          placeholder={`${Messages.substitute()}: ${entry.members.find((m) => m.uid === substituting)?.displayName}`}
          disabled={busy}
          testId="substitute-picker"
          onPick={(picked) =>
            void run(async () => {
              await act(
                tournamentApi.player(tournament.code, event.event, picked.uid, {
                  do: "substitute",
                  for: substituting!,
                }),
              );
              setSubstituting(null);
            })
          }
        />
        <Button size="small" color="inherit" className={styles.plainButton} onClick={() => setSubstituting(null)}>
          {Messages.cancel()}
        </Button>
      </li>
    );

  return (
    <div className={styles.tabScroll} data-testid="entrants">
      {error && <p className={styles.error}>{error}</p>}
      {/* (Its admins have the count over the tabs, beside Start.) */}
      {checking && !ctx.canAdmin && (
        <div className={styles.tabBar}>
          <span className={styles.dim}>{Messages.checkedInCount(here, all)}</span>
        </div>
      )}
      {/* A linked tournament: who signed up on start.gg or parry.gg, and which account each is. */}
      <PlatformPeople ctx={ctx} />
      {event.entries.length === 0 && tournament.platform == null && (
        <p className={styles.notice}>0/{event.settings.cap}</p>
      )}
      <ul className={styles.entrants}>
        {whole.map((entry, index) => (
          <React.Fragment key={entry.id}>
            <li className={clsx(styles.entrantRow, entry.out && styles.out, entry.id === you?.entry && styles.ownRow)}>
              <span className={styles.seedCell}>{seedsShown ? entry.seed ?? index + 1 : ""}</span>
              <span className={clsx(styles.members, doubles && styles.team)}>
                {entry.members.map((m, i) => memberCell(m, doubles ? (i === 0 ? 0 : 1) : undefined))}
                {/* A linked event's entrant nobody here is matched to yet: its name there. */}
                {entry.members.length === 0 && entry.name && <PlatformEntrant entry={entry} />}
              </span>
              {entryTools(entry)}
              <span className={styles.placeCell}>
                {entry.out && <span className={styles.problem}>{Messages.dq()}</span>}
                {entry.place != null && Messages.place(entry.place)}
              </span>
            </li>
            {substituteRow(entry)}
          </React.Fragment>
        ))}
      </ul>
      {doubles && alone.length > 0 && (
        <>
          <h2 className={styles.partHeading}>{Messages.noPartner()}</h2>
          <ul className={styles.entrants}>
            {alone.map((entry) => {
              const member = entry.members[0];
              if (!member) {
                return null;
              }
              const askedMe = you?.askedBy.includes(member.uid) ?? false;
              const iAsked = you?.asking.includes(member.uid) ?? false;
              const self = member.uid === uid;
              const canAsk = uid != null && !self && !teamed && !started;
              const picked = pairing === member.uid;
              return (
                <React.Fragment key={entry.id}>
                  <li className={clsx(styles.entrantRow, self && styles.ownRow)}>
                    <span className={styles.seedCell} />
                    <span className={styles.members}>{memberCell(member)}</span>
                    <span className={styles.askCell}>
                      {canAsk && askedMe && (
                        <>
                          <Button
                            size="small"
                            color="inherit"
                            variant="outlined"
                            disabled={busy}
                            className={styles.plainButton}
                            onClick={() => void player(uid, { do: "enter", partner: member.uid })}
                          >
                            {Messages.accept()}
                          </Button>
                          <Button
                            size="small"
                            color="inherit"
                            disabled={busy}
                            className={styles.plainButton}
                            onClick={() => void player(uid, { do: "decline", partner: member.uid })}
                          >
                            {Messages.decline()}
                          </Button>
                        </>
                      )}
                      {canAsk && !askedMe && iAsked && (
                        <>
                          <span className={styles.dim}>{Messages.asked()}</span>
                          <Button
                            size="small"
                            color="inherit"
                            disabled={busy}
                            className={styles.plainButton}
                            onClick={() => void player(uid, { do: "decline", partner: member.uid })}
                          >
                            {Messages.cancel()}
                          </Button>
                        </>
                      )}
                      {canAsk && !askedMe && !iAsked && (
                        <Button
                          size="small"
                          color="inherit"
                          variant="outlined"
                          disabled={busy}
                          className={styles.plainButton}
                          data-testid={`ask-${member.uid}`}
                          onClick={() => void player(uid, { do: "enter", partner: member.uid })}
                        >
                          {Messages.ask()}
                        </Button>
                      )}
                      {/* Staff pair two: Pair on one (it becomes Cancel), then Pair on the other, lit until then. */}
                      {ctx.canAdmin && !started && (
                        <Button
                          size="small"
                          color="inherit"
                          variant="outlined"
                          disabled={busy}
                          className={clsx(styles.plainButton, pairing != null && !picked && styles.pairTarget)}
                          data-testid={`pair-${member.uid}`}
                          onClick={() => {
                            if (pairing == null) {
                              setPairing(member.uid);
                            } else if (picked) {
                              setPairing(null);
                            } else {
                              void player(pairing, { do: "enter", partner: member.uid });
                              setPairing(null);
                            }
                          }}
                        >
                          {picked ? Messages.cancel() : Messages.pair()}
                        </Button>
                      )}
                    </span>
                  </li>
                  {substituteRow(entry)}
                </React.Fragment>
              );
            })}
          </ul>
        </>
      )}
      <PlayerMenu target={menu} onClose={() => setMenu(null)} />
      <ConfirmPopup confirm={confirm} onClose={() => setConfirm(null)} />
    </div>
  );
};

export const Tool = ({
  label,
  icon,
  disabled,
  onClick,
}: {
  label: string;
  icon: React.ReactElement;
  disabled: boolean;
  onClick: () => void;
}) => (
  <Tooltip title={label} placement="top" disableInteractive={true}>
    <span>
      <IconButton size="small" aria-label={label} disabled={disabled} className={styles.toolButton} onClick={onClick}>
        {React.cloneElement(icon, { style: { fontSize: 16 } })}
      </IconButton>
    </span>
  </Tooltip>
);
