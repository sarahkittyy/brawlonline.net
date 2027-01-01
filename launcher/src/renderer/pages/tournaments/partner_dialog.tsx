import type { PlayerAction } from "@accounts/tournament_types";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";

import { tournamentApi } from "@/lib/tournaments/api";
import { act } from "@/lib/tournaments/use_tournaments";
import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";

import { PlayerPicker } from "./player_picker";
import { useAct } from "./set_panel";
import type { EventContext } from "./shared";
import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";
import own from "./you_strip.module.css";

/**
 * Asking for a partner in a doubles event: anyone, entered or not, by the launcher's player search (saying yes enters
 * them), or one of the entrants without a partner. Who was asked stays listed until they answer. It closes by itself
 * once the player has a partner (the strip shows it only without one).
 */
export const PartnerDialog = ({ ctx, onClose }: { ctx: EventContext; onClose: () => void }) => {
  const { tournament, event, uid } = ctx;
  const { busy, error, run } = useAct();
  const you = event.you;
  const send = (action: PlayerAction) =>
    void run(() => act(tournamentApi.player(tournament.code, event.event, uid!, action)));
  const asked = you?.asked ?? [];
  const waiting = new Set([...(you?.asking ?? []), ...(you?.askedBy ?? [])]);
  const alone = event.entries
    .filter((e) => !e.whole)
    .flatMap((e) => e.members)
    .filter((m) => m.uid !== uid);
  const button = (label: string, action: PlayerAction, testId?: string) => (
    <Button
      size="small"
      color="inherit"
      variant="outlined"
      disabled={busy}
      className={styles.plainButton}
      data-testid={testId}
      onClick={() => send(action)}
    >
      {label}
    </Button>
  );
  return (
    <Dialog open={true} onClose={onClose} maxWidth="xs" fullWidth={true}>
      <DialogTitle>{Messages.findPartner()}</DialogTitle>
      <DialogContent>
        <PlayerPicker
          placeholder={SpectateMessages.search()}
          disabled={busy}
          testId="partner-picker"
          onPick={(picked) => send({ do: "enter", partner: picked.uid })}
        />
        {error && <p className={styles.error}>{error}</p>}
        <ul className={own.partners}>
          {alone
            .filter((m) => you?.askedBy.includes(m.uid))
            .map((m) => (
              <li key={m.uid}>
                <span className={own.partnerName}>{m.displayName}</span>
                {button(Messages.accept(), { do: "enter", partner: m.uid })}
                {button(Messages.decline(), { do: "decline", partner: m.uid })}
              </li>
            ))}
          {asked.map((m) => (
            <li key={m.uid}>
              <span className={own.partnerName}>{m.displayName}</span>
              <span className={styles.dim}>{Messages.asked()}</span>
              {button(Messages.cancel(), { do: "decline", partner: m.uid })}
            </li>
          ))}
          {alone
            .filter((m) => !waiting.has(m.uid))
            .map((m) => (
              <li key={m.uid}>
                <span className={own.partnerName}>{m.displayName}</span>
                {button(Messages.ask(), { do: "enter", partner: m.uid }, `partner-ask-${m.uid}`)}
              </li>
            ))}
        </ul>
      </DialogContent>
      <DialogActions>
        <Button color="secondary" onClick={onClose}>
          {Messages.close()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
