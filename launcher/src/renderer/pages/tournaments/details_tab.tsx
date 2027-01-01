import type { EventSettings, StaffMember, StaffRole, TournamentEvent } from "@accounts/tournament_types";
import AlbumIcon from "@mui/icons-material/Album";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import PersonAddAlt1OutlinedIcon from "@mui/icons-material/PersonAddAlt1Outlined";
import RuleOutlinedIcon from "@mui/icons-material/RuleOutlined";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import MenuItem from "@mui/material/MenuItem";
import Switch from "@mui/material/Switch";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { useHasStockIcons } from "@/components/profile/character_icon";
import { useIsAdmin } from "@/lib/hooks/use_account";
import { tournamentApi } from "@/lib/tournaments/api";
import {
  canSave,
  hasStarted,
  inRange,
  putDetails,
  putEvent,
  RANGES,
  saveDetails,
  saveEvent,
  setLengths,
  useDetailsDraft,
  useEventDraft,
} from "@/lib/tournaments/drafts";
import { act, useTournaments } from "@/lib/tournaments/use_tournaments";
import { MainSlot } from "@/pages/home/overview/online_players/main_slot";

import type { Confirm } from "./confirm";
import { ConfirmPopup } from "./confirm";
import { EventGame, EventGameChips } from "./event_game";
import { EventGameField } from "./event_game_field";
import { Tip } from "./field_tip";
import { EventPlatformSetting, PlatformSetting } from "./platform_bits";
import { PlayerPicker } from "./player_picker";
import { useAct } from "./set_panel";
import type { EventContext } from "./shared";
import { roleName, settingsLine, startText } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * A tournament's details (docs/design/tournaments-ui.md §3.2): the description, the settings of the event shown as
 * facts, the staff. For its admins the same page edits in place, and is where a tournament or an event is cancelled or
 * deleted (what moves them on is over the tabs: next_step.tsx); an admin account also has Featured. What is typed and
 * not saved stays, whatever is opened meanwhile (lib/tournaments/drafts.ts).
 */
export const DetailsTab = ({
  ctx,
  onDeleted,
  onEvent,
}: {
  ctx: EventContext;
  onDeleted: () => void;
  /** Shows another event of the tournament here: the one just added, the first when this one was deleted. */
  onEvent: (event: number) => void;
}) => {
  const { tournament } = ctx;
  const adminAccount = useIsAdmin();
  const { busy, error, run } = useAct();
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const { name, description, starts, changed } = useDetailsDraft(tournament);
  const code = tournament.code;
  const isOwner = ctx.role === "owner";
  // One that people entered is cancelled before it is deleted, which tells them; one that is over is not cancelled.
  const over = tournament.phase === "complete";
  const entered = tournament.events.reduce((n, e) => n + e.entries.length, 0);
  const deletable = tournament.state !== "open" || over || entered === 0;
  const { event } = ctx;

  return (
    <div className={styles.tabScroll} data-testid="details">
      {error && <p className={styles.error}>{error}</p>}
      {ctx.canAdmin && <PlatformSetting ctx={ctx} />}
      <EventPlatformSetting ctx={ctx} />
      {ctx.canAdmin ? (
        <section className={styles.form}>
          <div className={styles.formRow}>
            <TextField
              size="small"
              fullWidth={false}
              className={styles.nameField}
              label={Messages.name()}
              value={name}
              inputProps={{ maxLength: 64 }}
              onChange={(e) => putDetails(code, { name: e.target.value })}
            />
            <TextField
              size="small"
              type="datetime-local"
              fullWidth={false}
              className={styles.dateField}
              label={Messages.starts()}
              value={starts}
              InputLabelProps={{ shrink: true }}
              onChange={(e) => putDetails(code, { starts: e.target.value })}
            />
          </div>
          <TextField
            size="small"
            label={Messages.description()}
            value={description}
            multiline={true}
            minRows={2}
            maxRows={8}
            inputProps={{ maxLength: 2000 }}
            onChange={(e) => putDetails(code, { description: e.target.value })}
          />
          <div className={styles.formRow}>
            <Tip text={Messages.tipListed()}>
              <label className={styles.switchLine}>
                <Switch
                  size="small"
                  checked={tournament.listed}
                  disabled={busy}
                  onChange={(e) => void run(() => act(tournamentApi.update(code, { listed: e.target.checked })))}
                />
                {Messages.listed()}
              </label>
            </Tip>
            {adminAccount && (
              <label className={styles.switchLine}>
                <Switch
                  size="small"
                  checked={tournament.featured}
                  disabled={busy}
                  onChange={(e) => void run(() => act(tournamentApi.setFeatured(code, e.target.checked)))}
                />
                {Messages.featuredToggle()}
              </label>
            )}
            <span className={styles.grow} />
            {changed && <span className={styles.unsaved}>{Messages.unsaved()}</span>}
            <Button
              size="small"
              color="inherit"
              variant="outlined"
              className={styles.plainButton}
              disabled={busy || !changed || name.trim() === ""}
              data-testid="details-save"
              onClick={() => void run(() => saveDetails(tournament))}
            >
              {Messages.save()}
            </Button>
          </div>
          <div className={styles.formRow}>
            <span className={styles.grow} />
            {tournament.state === "open" && !over && (
              <Button
                size="small"
                color="inherit"
                className={styles.plainButton}
                disabled={busy}
                onClick={() =>
                  setConfirm({
                    title: Messages.sure(`${Messages.cancelTournament()}: ${tournament.name}`),
                    act: Messages.cancelTournament(),
                    dismiss: Messages.close(),
                    danger: true,
                    final: true,
                    body: (
                      <p>
                        {Messages.entrants()}: {entered}
                      </p>
                    ),
                    go: () => void run(() => act(tournamentApi.setState(code, "cancelled"))),
                  })
                }
              >
                {Messages.cancelTournament()}
              </Button>
            )}
            {isOwner && deletable && (
              <Button
                size="small"
                color="inherit"
                className={styles.plainButton}
                disabled={busy}
                onClick={() =>
                  setConfirm({
                    title: Messages.sure(`${Messages.delete()}: ${tournament.name}`),
                    act: Messages.delete(),
                    danger: true,
                    final: true,
                    go: () =>
                      void run(async () => {
                        await tournamentApi.remove(code);
                        useTournaments.getState().forget(code);
                        void useTournaments.getState().refreshList();
                        onDeleted();
                      }),
                  })
                }
              >
                {Messages.delete()}
              </Button>
            )}
          </div>
        </section>
      ) : (
        <section className={styles.readDetails}>
          {tournament.description && <p className={styles.description}>{tournament.description}</p>}
          <dl className={styles.factList}>
            {startText(tournament.startsAt) && (
              <>
                <dt>{Messages.starts()}</dt>
                <dd>{startText(tournament.startsAt)}</dd>
              </>
            )}
          </dl>
        </section>
      )}

      {/* The event shown: another's settings are under its own tab. */}
      {ctx.canAdmin ? (
        <EventEditor
          key={event.event}
          ctx={ctx}
          event={event}
          only={tournament.events.length === 1}
          confirm={setConfirm}
          onDeleted={() => onEvent(tournament.events.find((e) => e !== event)?.event ?? 1)}
        />
      ) : (
        <section className={styles.readDetails}>
          <h2 className={styles.partHeading}>{event.name}</h2>
          <EventFacts settings={event.settings} />
        </section>
      )}
      {ctx.canAdmin && tournament.events.length < 8 && (
        <div className={clsx(styles.formRow, styles.addEventRow)}>
          <span className={styles.dim}>{Messages.addEvent()}</span>
          {([1, 2] as const).map((players) => (
            <Button
              key={players}
              size="small"
              color="inherit"
              variant="outlined"
              className={styles.plainButton}
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  const view = await act(tournamentApi.addEvent(code, { players }));
                  onEvent(Math.max(...view.events.map((e) => e.event)));
                })
              }
            >
              {players === 1 ? Messages.singles() : Messages.doubles()}
            </Button>
          ))}
        </div>
      )}

      <StaffList ctx={ctx} />

      <ConfirmPopup confirm={confirm} onClose={() => setConfirm(null)} />
    </div>
  );
};

const EventFacts = ({ settings }: { settings: EventSettings }) => (
  <dl className={styles.factList}>
    <dt>{Messages.format()}</dt>
    <dd>{settingsLine(settings).join(", ")}</dd>
    <dt>{Messages.gameWord()}</dt>
    <dd>{settings.game ? <EventGameChips game={settings.game} mods={null} /> : <EventGame settings={settings} />}</dd>
    {!settings.game && (
      <>
        <dt>{Messages.ruleset()}</dt>
        <dd>{settings.ruleset ?? Messages.noneWord()}</dd>
      </>
    )}
    <dt>{Messages.cap()}</dt>
    <dd>{settings.cap}</dd>
    <dt>{Messages.absence()}</dt>
    <dd>
      {Messages.seconds(settings.absenceSeconds)},{" "}
      {settings.absenceForfeits ? Messages.absenceForfeits() : Messages.staffDecide()}
    </dd>
    <dt>{Messages.confirmTime()}</dt>
    <dd>{Messages.seconds(settings.confirmSeconds)}</dd>
    <dt>{Messages.objectTime()}</dt>
    <dd>{Messages.seconds(settings.objectSeconds)}</dd>
  </dl>
);

/**
 * A number as it is typed: nothing is corrected under the TO's hands. One that is out of its range, or not there yet,
 * is red with the range under it, and the settings cannot be saved until it is in it.
 */
const Num = ({
  label,
  value,
  range,
  step = 1,
  disabled,
  tip,
  onChange,
}: {
  label: string;
  value: number;
  range: readonly [number, number];
  step?: number;
  disabled?: boolean;
  /** What the setting does: an (i) in the box's corner, the sentence on hovering the box. */
  tip?: string;
  onChange: (value: number) => void;
}) => {
  // What is in the box while it is typed in ("" and "05" are not numbers to show back as they are).
  const [text, setText] = useState<string | null>(null);
  const read = (typed: string) => (typed.trim() === "" ? NaN : Number(typed));
  const typed = text != null && Object.is(read(text), value) ? text : Number.isFinite(value) ? String(value) : "";
  const wrong = !inRange(value, range);
  const field = (
    <TextField
      size="small"
      type="number"
      fullWidth={false}
      label={label}
      value={typed}
      disabled={disabled}
      error={wrong}
      helperText={wrong ? range.join("–") : undefined}
      className={styles.numField}
      inputProps={{ min: range[0], max: range[1], step }}
      onChange={(e) => {
        setText(e.target.value);
        onChange(read(e.target.value));
      }}
    />
  );
  return tip ? <Tip text={tip}>{field}</Tip> : field;
};

/** A set's length: one of the few it can be. */
const Length = ({
  label,
  value,
  lengths,
  disabled,
  onChange,
}: {
  label: string;
  value: number;
  lengths: number[];
  disabled: boolean;
  onChange: (value: number) => void;
}) => (
  <TextField
    select={true}
    size="small"
    fullWidth={false}
    label={label}
    value={value}
    disabled={disabled}
    error={!lengths.includes(value)}
    className={styles.numField}
    onChange={(e) => onChange(Number(e.target.value))}
  >
    {/* (A length another game had, which this one cannot: shown, in red, until another is picked.) */}
    {[...new Set([...lengths, value])].map((n) => (
      <MenuItem key={n} value={n}>
        {n}
      </MenuItem>
    ))}
  </TextField>
);

/** The placings a longer set length can start from: a bracket's rounds end at these. */
const FINALS_FROM = [2, 3, 4, 6, 8, 12, 16, 24, 32];

/** One event's name and settings, and deleting it. */
const EventEditor = ({
  ctx,
  event,
  only,
  confirm,
  onDeleted,
}: {
  ctx: EventContext;
  event: TournamentEvent;
  /** The tournament's only event cannot be deleted. */
  only: boolean;
  confirm: (c: Confirm) => void;
  onDeleted: () => void;
}) => {
  const code = ctx.tournament.code;
  const { busy, error, run } = useAct();
  const { name, settings: s, changed } = useEventDraft(code, event);
  const started = hasStarted(event);
  const put = (settings: Partial<EventSettings>) => putEvent(code, event.event, { settings });
  const double = s.format.type === "double-elimination";
  const lengths = setLengths(s);
  const navigate = useNavigate();

  return (
    <section className={styles.form} data-testid={`event-editor-${event.event}`}>
      <div className={styles.formRow}>
        <TextField
          size="small"
          fullWidth={false}
          className={styles.nameField}
          label={Messages.name()}
          value={name}
          inputProps={{ maxLength: 64 }}
          onChange={(e) => putEvent(code, event.event, { name: e.target.value })}
        />
        <TextField
          select={true}
          size="small"
          fullWidth={false}
          value={s.players}
          disabled={started || event.entries.length > 0}
          className={styles.selectField}
          onChange={(e) => put({ players: Number(e.target.value) as 1 | 2 })}
        >
          <MenuItem value={1}>{Messages.singles()}</MenuItem>
          <MenuItem value={2}>{Messages.doubles()}</MenuItem>
        </TextField>
        <TextField
          select={true}
          size="small"
          fullWidth={false}
          label={Messages.format()}
          value={s.format.type}
          disabled={started}
          className={styles.selectField}
          onChange={(e) =>
            put({
              format:
                e.target.value === "double-elimination"
                  ? { type: "double-elimination", grandFinalReset: true }
                  : { type: "single-elimination", thirdPlace: false },
            })
          }
        >
          <MenuItem value="double-elimination">{Messages.doubleElimination()}</MenuItem>
          <MenuItem value="single-elimination">{Messages.singleElimination()}</MenuItem>
        </TextField>
        <Tip text={double ? Messages.tipGrandFinalReset() : Messages.tipThirdPlace()}>
          <label className={styles.switchLine}>
            <Switch
              size="small"
              disabled={started}
              checked={s.format.type === "double-elimination" ? s.format.grandFinalReset : s.format.thirdPlace}
              onChange={(e) =>
                put({
                  format: double
                    ? { type: "double-elimination", grandFinalReset: e.target.checked }
                    : { type: "single-elimination", thirdPlace: e.target.checked },
                })
              }
            />
            {double ? Messages.grandFinalResetSetting() : Messages.thirdPlaceSetting()}
          </label>
        </Tip>
      </div>
      <div className={styles.formRow}>
        <EventGameField
          settings={s}
          put={put}
          run={run}
          disabled={started || busy}
          testId={`event-game-${event.event}`}
        />
        <Tooltip title={Messages.manageOtherGames()} placement="top" disableInteractive={true}>
          <IconButton
            size="small"
            aria-label={Messages.manageOtherGames()}
            data-testid="manage-other-games"
            onClick={() => navigate("/main/other-games")}
          >
            <AlbumIcon fontSize="small" />
          </IconButton>
        </Tooltip>
        {s.game && <EventGameChips game={s.game} mods={null} named={false} />}
      </div>
      <div className={styles.formRow}>
        {!s.game && (
          <>
            <TextField
              size="small"
              fullWidth={false}
              label={Messages.ruleset()}
              value={s.ruleset ?? ""}
              disabled={started}
              className={styles.numField}
              inputProps={{ maxLength: 6, spellCheck: false }}
              onChange={(e) => put({ ruleset: e.target.value.trim().toUpperCase() || null })}
            />
            <Tooltip title={Messages.findRulesets()} placement="top" disableInteractive={true}>
              <IconButton
                size="small"
                aria-label={Messages.findRulesets()}
                data-testid="find-rulesets"
                onClick={() => navigate("/main/rulesets")}
              >
                <RuleOutlinedIcon fontSize="small" />
              </IconButton>
            </Tooltip>
          </>
        )}
        <Length
          label={Messages.setLength()}
          value={s.bestOf}
          lengths={lengths}
          disabled={started}
          onChange={(bestOf) => put({ bestOf })}
        />
        <Length
          label={Messages.finalsLength()}
          value={s.finalsBestOf}
          lengths={lengths}
          disabled={started}
          onChange={(finalsBestOf) => put({ finalsBestOf })}
        />
        <Tip text={Messages.tipFinalsFrom()}>
          <TextField
            select={true}
            size="small"
            fullWidth={false}
            label={Messages.finalsFrom()}
            value={s.finalsFrom}
            disabled={started}
            className={styles.numField}
            data-testid={`event-finals-from-${event.event}`}
            onChange={(e) => put({ finalsFrom: Number(e.target.value) })}
          >
            <MenuItem value={0}>{Messages.off()}</MenuItem>
            {[...new Set([...FINALS_FROM, s.finalsFrom])]
              .filter((n) => n > 0)
              .sort((a, b) => a - b)
              .map((n) => (
                <MenuItem key={n} value={n}>
                  {Messages.top(n)}
                </MenuItem>
              ))}
          </TextField>
        </Tip>
        <Num
          label={Messages.cap()}
          value={s.cap}
          range={RANGES.cap}
          disabled={started}
          tip={Messages.tipCap()}
          onChange={(cap) => put({ cap })}
        />
      </div>
      <div className={styles.formRow}>
        <Num
          label={`${Messages.absence()} (s)`}
          value={s.absenceSeconds}
          range={RANGES.absenceSeconds}
          step={30}
          tip={Messages.tipAbsence()}
          onChange={(absenceSeconds) => put({ absenceSeconds })}
        />
        {/* The words say what happens to an absent player as the switch stands. */}
        <label className={styles.switchLine}>
          <Switch
            size="small"
            checked={s.absenceForfeits}
            data-testid={`event-absence-forfeits-${event.event}`}
            onChange={(e) => put({ absenceForfeits: e.target.checked })}
          />
          {s.absenceForfeits ? Messages.absenceForfeits() : Messages.absenceStaff()}
        </label>
        <Num
          label={`${Messages.confirmTime()} (s)`}
          value={s.confirmSeconds}
          range={RANGES.confirmSeconds}
          step={10}
          tip={Messages.tipConfirm()}
          onChange={(confirmSeconds) => put({ confirmSeconds })}
        />
        <Num
          label={`${Messages.objectTime()} (s)`}
          value={s.objectSeconds}
          range={RANGES.objectSeconds}
          step={30}
          tip={Messages.tipObject()}
          onChange={(objectSeconds) => put({ objectSeconds })}
        />
      </div>
      {error && <p className={styles.error}>{error}</p>}
      <div className={styles.formRow}>
        <span className={styles.grow} />
        {!only && !started && (
          <Button
            size="small"
            color="inherit"
            className={styles.plainButton}
            disabled={busy}
            onClick={() =>
              confirm({
                title: Messages.sure(`${Messages.delete()}: ${event.name}`),
                act: Messages.delete(),
                danger: true,
                final: true,
                body: (
                  <p>
                    {Messages.entrants()}: {event.entries.length}
                  </p>
                ),
                go: () =>
                  void run(async () => {
                    await act(tournamentApi.removeEvent(code, event.event));
                    onDeleted();
                  }),
              })
            }
          >
            {Messages.delete()}
          </Button>
        )}
        {changed && <span className={styles.unsaved}>{Messages.unsaved()}</span>}
        <Button
          size="small"
          color="inherit"
          variant="outlined"
          className={styles.plainButton}
          disabled={busy || !changed || !canSave(name, s)}
          data-testid={`event-save-${event.event}`}
          onClick={() => void run(() => saveEvent(code, event.event))}
        >
          {Messages.save()}
        </Button>
      </div>
    </section>
  );
};

/** The staff by level; for admins, each one's level, handing the tournament over, taking them off, adding one. */
const StaffList = ({ ctx }: { ctx: EventContext }) => {
  const { tournament } = ctx;
  const adminAccount = useIsAdmin();
  const { busy, error, run } = useAct();
  const hasStockIcons = useHasStockIcons();
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const code = tournament.code;
  const canHandOver = ctx.role === "owner" || adminAccount;
  const setRole = (member: StaffMember, role: StaffRole) =>
    run(() => act(tournamentApi.setStaff(code, member.uid, role)));
  // Owner is a level like the others in the menu; picking it hands the tournament over, so it asks first.
  const pickRole = (member: StaffMember, role: StaffRole) =>
    role === "owner"
      ? setConfirm({
          title: Messages.makeOwner(member.displayName),
          act: Messages.confirm(),
          go: () => void setRole(member, "owner"),
        })
      : void setRole(member, role);
  const shown = tournament.staff.filter((m) => ctx.canAdmin || !m.banned);
  if (shown.length === 0 && !ctx.canAdmin) {
    return null;
  }
  return (
    <section className={styles.readDetails} data-testid="staff-list">
      <h2 className={styles.partHeading}>{Messages.staff()}</h2>
      {error && <p className={styles.error}>{error}</p>}
      <ul className={styles.entrants}>
        {shown.map((member) => (
          <li key={member.uid} className={styles.entrantRow}>
            <span className={styles.members}>
              <span className={styles.member}>
                {hasStockIcons && (
                  <MainSlot main={member.main} icon={member.mainIcon} iconLabel={member.mainIconLabel} />
                )}
                <span className={styles.memberName}>{member.displayName}</span>
                <span className={styles.code}>{member.connectCode}</span>
              </span>
            </span>
            {ctx.canAdmin && member.role !== "owner" ? (
              <>
                <TextField
                  select={true}
                  size="small"
                  fullWidth={false}
                  variant="standard"
                  value={member.role}
                  disabled={busy}
                  className={styles.roleSelect}
                  onChange={(e) => pickRole(member, e.target.value as StaffRole)}
                >
                  {canHandOver && <MenuItem value="owner">{Messages.owner()}</MenuItem>}
                  <MenuItem value="admin">{Messages.admin()}</MenuItem>
                  <MenuItem value="mod">{Messages.mod()}</MenuItem>
                </TextField>
                <Tooltip title={Messages.remove()} placement="top" disableInteractive={true}>
                  <span>
                    <IconButton
                      size="small"
                      aria-label={`${Messages.remove()}: ${member.displayName}`}
                      disabled={busy}
                      onClick={() => void run(() => act(tournamentApi.removeStaff(code, member.uid)))}
                    >
                      <DeleteOutlineRoundedIcon style={{ fontSize: 18 }} />
                    </IconButton>
                  </span>
                </Tooltip>
              </>
            ) : (
              <span className={styles.roleTag} data-role={member.role}>
                {roleName(member.role)}
              </span>
            )}
          </li>
        ))}
        {/* The next member: a row of the list like the others, where their icon and name will be. */}
        {ctx.canAdmin && (
          <li className={clsx(styles.entrantRow, styles.addStaffRow)}>
            <span className={styles.members}>
              <span className={styles.member}>
                {hasStockIcons && (
                  <span className={styles.addStaffIcon}>
                    <PersonAddAlt1OutlinedIcon style={{ fontSize: 18 }} />
                  </span>
                )}
                <PlayerPicker
                  placeholder={Messages.addStaff()}
                  disabled={busy}
                  testId="add-staff"
                  className={styles.staffPicker}
                  onPick={(picked) => void run(() => act(tournamentApi.setStaff(code, picked.uid, "mod")))}
                />
              </span>
            </span>
          </li>
        )}
      </ul>
      <ConfirmPopup confirm={confirm} onClose={() => setConfirm(null)} />
    </section>
  );
};
