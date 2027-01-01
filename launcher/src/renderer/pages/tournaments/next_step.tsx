import type { TournamentEvent } from "@accounts/tournament_types";
import HowToRegOutlinedIcon from "@mui/icons-material/HowToRegOutlined";
import OpenInNewRoundedIcon from "@mui/icons-material/OpenInNewRounded";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogTitle from "@mui/material/DialogTitle";
import { useState } from "react";

import { tournamentApi } from "@/lib/tournaments/api";
import {
  canSave,
  dropDetails,
  dropEvent,
  hasStarted,
  saveDetails,
  saveEvent,
  useDetailsDraft,
  useEventDraft,
  useUnsaved,
} from "@/lib/tournaments/drafts";
import { checkedIn, startOutcome } from "@/lib/tournaments/staff";
import { act, useTournaments } from "@/lib/tournaments/use_tournaments";

import { ConfirmPopup } from "./confirm";
import { useAct } from "./set_panel";
import type { EventContext } from "./shared";
import { entryName } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/**
 * What moves a tournament on, for its admins, over the tabs whichever is open (docs/design/tournaments-ui.md §3.2):
 * publishing a draft; then, for the event shown, opening check-in (and closing it again) and the start. Each says what
 * it does before it is done, and settings typed and not saved are saved or discarded first: an event never starts with
 * others than the ones on screen.
 */
export const NextStep = ({ ctx }: { ctx: EventContext }) => {
  const { tournament, event } = ctx;
  const code = tournament.code;
  const { busy, error, run } = useAct();
  const [asking, setAsking] = useState<"publish" | "start" | null>(null);
  const [unsaved, setUnsaved] = useState<"publish" | "start" | null>(null);
  const details = useDetailsDraft(tournament);
  const draft = useEventDraft(code, event);
  const dirty = useUnsaved(tournament);
  if (!ctx.canAdmin || tournament.state === "cancelled" || (tournament.state === "open" && hasStarted(event))) {
    return null;
  }

  // Publishing shows the whole tournament; a start is of this event's settings.
  const waiting = (step: "publish" | "start") => (step === "publish" ? dirty.length > 0 : draft.changed);
  const ask = (step: "publish" | "start") => {
    void useTournaments.getState().refresh(code);
    if (waiting(step)) {
      setUnsaved(step);
    } else {
      setAsking(step);
    }
  };
  const settle = async (keep: boolean) => {
    const step = unsaved;
    const parts = step === "publish" ? dirty : [event.event];
    setUnsaved(null);
    const done = await run(async () => {
      for (const part of parts) {
        if (keep) {
          await (part === 0 ? saveDetails(tournament) : saveEvent(code, part));
        } else if (part === 0) {
          dropDetails(code);
        } else {
          dropEvent(code, part);
        }
      }
    });
    if (done) {
      setAsking(step);
    }
  };
  const saveable = (unsaved === "publish" ? details.name.trim() !== "" : true) && canSave(draft.name, draft.settings);

  // A start.gg event's bracket is started there; its page opens.
  const there = tournament.platform?.platform === "startgg" ? event.platform?.admin : undefined;
  const linked = event.platform != null && tournament.platform?.platform === "startgg";
  const [here, all] = checkedIn(event);
  const checking = event.state === "check-in";
  const goTo = (to: "registration" | "check-in" | "running") =>
    void run(() => act(tournamentApi.setEventState(code, event.event, to)));

  return (
    <div className={styles.nextStep} data-testid="next-step">
      {checking && (
        <span className={styles.nextFact} data-testid="checked-in-count">
          <HowToRegOutlinedIcon style={{ fontSize: 16 }} />
          {Messages.checkedInCount(here, all)}
        </span>
      )}
      {error && <span className={styles.error}>{error}</span>}
      <span className={styles.grow} />
      {tournament.state === "draft" ? (
        <Button
          variant="contained"
          color="primary"
          disableElevation={true}
          disabled={busy}
          className={styles.frameButton}
          data-testid="tournament-publish"
          onClick={() => ask("publish")}
        >
          {Messages.publish()}
        </Button>
      ) : (
        <>
          <Button
            size="small"
            color="inherit"
            variant="outlined"
            className={styles.plainButton}
            disabled={busy}
            data-testid={`event-check-in-${event.event}`}
            onClick={() => goTo(checking ? "registration" : "check-in")}
          >
            {checking ? Messages.closeCheckIn() : Messages.openCheckIn()}
          </Button>
          {(there || !linked) && (
            <Button
              variant="contained"
              color="primary"
              disableElevation={true}
              className={styles.frameButton}
              disabled={busy}
              data-testid={`event-start-${event.event}`}
              endIcon={there && <OpenInNewRoundedIcon style={{ fontSize: 14 }} />}
              onClick={() => (there ? void window.launcher.shell.openExternal(there) : ask("start"))}
            >
              {Messages.start()}
            </Button>
          )}
        </>
      )}

      <Dialog open={unsaved != null} onClose={() => setUnsaved(null)} data-testid="unsaved">
        <DialogTitle>{Messages.unsaved()}</DialogTitle>
        <DialogActions>
          <Button color="secondary" onClick={() => setUnsaved(null)}>
            {Messages.cancel()}
          </Button>
          <Button color="secondary" onClick={() => void settle(false)}>
            {Messages.discard()}
          </Button>
          <Button color="primary" disabled={busy || !saveable} onClick={() => void settle(true)}>
            {Messages.save()}
          </Button>
        </DialogActions>
      </Dialog>
      <ConfirmPopup
        confirm={
          asking === "publish"
            ? {
                title: Messages.sure(`${Messages.publish()}: ${tournament.name}`),
                act: Messages.publish(),
                final: true,
                body: <p>{tournament.listed ? Messages.publishListed() : Messages.publishLinkOnly()}</p>,
                go: () => void run(() => act(tournamentApi.setState(code, "open"))),
              }
            : asking === "start"
            ? {
                title: Messages.sure(`${Messages.start()}: ${event.name}`),
                act: Messages.start(),
                final: true,
                go: () => goTo("running"),
                // (A linked event's entrants are the platform's.)
                ...(event.platform ? {} : startAsk(event)),
              }
            : null
        }
        onClose={() => setAsking(null)}
      />
    </div>
  );
};

/** What a start does with the entries as they are now, looked at again with every read while the popup is open. */
function startAsk(event: TournamentEvent) {
  const { stay, dropped } = startOutcome(event);
  const body = (
    <>
      <p>
        {Messages.entrants()}: {stay.length}
      </p>
      {dropped.length > 0 && (
        <div data-testid="start-dropped">
          <p className={styles.problem}>
            {Messages.takenOut()}: {dropped.length}
          </p>
          <ul className={styles.droppedList}>
            {dropped.map(({ entry, why, missing }) => (
              <li key={entry.id}>
                <span>{entryName(entry)}</span>
                <span className={styles.dim}>
                  {why === "partner"
                    ? Messages.noPartner()
                    : missing.length < entry.members.length
                    ? `${Messages.notCheckedIn()}: ${missing.map((m) => m.displayName).join(", ")}`
                    : Messages.notCheckedIn()}
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
  const blocked =
    stay.length >= 2 ? undefined : event.state === "check-in" ? Messages.needTwoCheckedIn() : Messages.needTwo();
  return { body, blocked };
}
