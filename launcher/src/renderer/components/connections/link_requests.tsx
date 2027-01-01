import type { LinkRequest } from "@accounts/tournament_types";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import OpenInNewRoundedIcon from "@mui/icons-material/OpenInNewRounded";
import Dialog from "@mui/material/Dialog";
import { clsx } from "clsx";
import React, { useState } from "react";

import social from "@/components/social/social.module.css";
import { shownRequests, useConnections } from "@/lib/connections/use_connections";
import { useToasts } from "@/lib/hooks/use_toasts";

import { ConnectionsMessages as Messages } from "./connections.messages";
import styles from "./connections.module.css";

/**
 * The corner cards of the parry.gg users who say they are this account (docs/design/tournaments.md §21):
 * View is the only button, and the X puts a card away until the launcher is next opened. In the invites' stack (components/social/invite_notifications).
 */
export const LinkRequestCards = React.memo(function LinkRequestCards() {
  const links = useConnections((s) => s.links);
  const hidden = useConnections((s) => s.hidden);
  return (
    <>
      {shownRequests(links, hidden)
        .slice(-3)
        .map((request) => (
          <Card key={request.id} request={request} />
        ))}
    </>
  );
});

const Card = ({ request }: { request: LinkRequest }) => {
  const hide = useConnections((s) => s.hide);
  const ask = useConnections((s) => s.ask);
  return (
    <div
      className={clsx(social.invite, social.tournamentCard)}
      role="alertdialog"
      data-testid={`link-request-${request.id}`}
    >
      <div className={social.tournamentCardName}>{Messages.linkWithParry()}</div>
      <div className={social.inviteDetail}>
        {request.name}
        {request.tournament && ` · ${request.tournament.name}`}
      </div>
      <div className={social.inviteActions}>
        <button type="button" className={social.yes} data-testid="link-request-view" onClick={() => ask(request.id)}>
          {Messages.view()}
        </button>
      </div>
      <button
        type="button"
        className={clsx(social.iconButton, social.inviteClose)}
        aria-label={Messages.dismiss()}
        data-testid="link-request-close"
        onClick={() => hide(request.id)}
      >
        <CloseRoundedIcon style={{ fontSize: 15 }} />
      </button>
    </div>
  );
};

/**
 * "Is this you?": the parry.gg profile by its name and its address, and Yes / No. Yes links the account to it for
 * good; No keeps that parry.gg user from asking again. Opened from a card's View, from Settings > Connections and
 * from the tournament the request came from.
 */
export const LinkRequestDialog = React.memo(function LinkRequestDialog() {
  const asking = useConnections((s) => s.asking);
  const request = useConnections((s) => s.links?.requests.find((r) => r.id === s.asking));
  const ask = useConnections((s) => s.ask);
  const answer = useConnections((s) => s.answer);
  const { showError } = useToasts();
  const [busy, setBusy] = useState(false);
  const say = async (yes: boolean) => {
    if (!request) {
      return;
    }
    setBusy(true);
    try {
      await answer(request.id, yes);
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={asking != null && request != null} onClose={() => ask(null)} maxWidth="xs" fullWidth={true}>
      {request && (
        <div className={styles.ask} data-testid="link-request-dialog">
          <h2 className={styles.askTitle}>{Messages.isThisYou()}</h2>
          <div className={styles.askProfile}>
            <span className={styles.platform}>parry.gg</span>
            <span className={styles.askName}>{request.name}</span>
          </div>
          <button
            type="button"
            className={styles.askLink}
            onClick={() => void window.launcher.shell.openExternal(request.url)}
          >
            {request.url}
            <OpenInNewRoundedIcon style={{ fontSize: 14 }} />
          </button>
          <p className={styles.askNote}>{Messages.adjustLater()}</p>
          <div className={styles.askActions}>
            <button
              type="button"
              className={styles.filled}
              disabled={busy}
              data-testid="link-request-yes"
              onClick={() => void say(true)}
            >
              {Messages.yes()}
            </button>
            <button
              type="button"
              className={styles.outlined}
              disabled={busy}
              data-testid="link-request-no"
              onClick={() => void say(false)}
            >
              {Messages.no()}
            </button>
          </div>
        </div>
      )}
    </Dialog>
  );
});
