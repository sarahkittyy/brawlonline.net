import type { PlatformName } from "@accounts/tournament_types";
import InfoOutlinedIcon from "@mui/icons-material/InfoOutlined";
import LinkOffRoundedIcon from "@mui/icons-material/LinkOffRounded";
import LinkRoundedIcon from "@mui/icons-material/LinkRounded";
import OpenInNewRoundedIcon from "@mui/icons-material/OpenInNewRounded";
import Dialog from "@mui/material/Dialog";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useState } from "react";

import { ConnectionsMessages as Messages } from "@/components/connections/connections.messages";
import styles from "@/components/connections/connections.module.css";
import { LinkRequestDialog } from "@/components/connections/link_requests";
import { platformName, useConnections } from "@/lib/connections/use_connections";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useTournamentsShown } from "@/lib/tournaments/use_tournaments";

import { SETTINGS_GROUP } from "../paths";
import { SettingGroup, SettingSearchItem } from "../settings_kit";

/**
 * Settings > Connections (docs/design/tournaments.md §21): the account's links to
 * start.gg and parry.gg. start.gg is linked by its own login, from the Link button. parry.gg has no login to offer:
 * it is linked by typing the connect code at a sign-up there and saying Yes to the request that follows, so its row
 * has no button to press, only how; the requests waiting for an answer are listed under it, and the ones the
 * account said No to can be asked again.
 */
export const ConnectionsGroup = React.memo(function ConnectionsGroup() {
  const links = useConnections((s) => s.links);
  const load = useConnections((s) => s.load);
  const ask = useConnections((s) => s.ask);
  const unlink = useConnections((s) => s.unlink);
  const resetDeclined = useConnections((s) => s.resetDeclined);
  const linkStartgg = useConnections((s) => s.linkStartgg);
  const { showError } = useToasts();
  const [unlinking, setUnlinking] = useState<PlatformName | null>(null);
  const [resetting, setResetting] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void load();
  }, [load]);
  const run = async (what: () => Promise<void>) => {
    setBusy(true);
    try {
      await what();
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
    }
  };
  const linkOf = (platform: PlatformName) => links?.links.find((l) => l.platform === platform);
  const startgg = linkOf("startgg");
  const parry = linkOf("parry");
  // parry.gg is linked through a tournament of ours alone, so its row waits until this player sees them.
  const tournamentsShown = useTournamentsShown();
  const showParry = tournamentsShown || parry != null;
  const canLinkStartgg = links?.available.includes("startgg") ?? false;

  const who = (platform: PlatformName) => {
    const link = linkOf(platform);
    if (!link) {
      return (
        <span className={styles.rowState}>
          <LinkOffRoundedIcon style={{ fontSize: 16 }} />
          {Messages.notLinked()}
        </span>
      );
    }
    return (
      <span className={styles.rowState}>
        <LinkRoundedIcon className={styles.fine} style={{ fontSize: 16 }} />
        <span className={styles.rowWho}>{link.name || link.id}</span>
        {link.url && (
          <button
            type="button"
            className={styles.textButton}
            aria-label={Messages.open()}
            onClick={() => void window.launcher.shell.openExternal(link.url)}
          >
            <OpenInNewRoundedIcon style={{ fontSize: 14, verticalAlign: "middle" }} />
          </button>
        )}
      </span>
    );
  };
  const unlinkButton = (platform: PlatformName) => (
    <button
      type="button"
      className={clsx(styles.outlined, styles.small)}
      disabled={busy}
      data-testid={`unlink-${platform}`}
      onClick={() => setUnlinking(platform)}
    >
      {Messages.unlink()}
    </button>
  );

  return (
    <SettingGroup title={Messages.connections()} id={SETTINGS_GROUP.connections} whole={true}>
      <div className={styles.rows} data-testid="connections-settings">
        <SettingSearchItem className={styles.row} testId="connection-startgg">
          <div className={styles.rowHead}>
            <span className={styles.rowName}>start.gg</span>
            {who("startgg")}
            {startgg
              ? unlinkButton("startgg")
              : canLinkStartgg && (
                  <button
                    type="button"
                    className={clsx(styles.filled, styles.small)}
                    disabled={busy}
                    data-testid="link-startgg"
                    onClick={() => void run(() => linkStartgg())}
                  >
                    {Messages.link()}
                  </button>
                )}
          </div>
        </SettingSearchItem>
        {showParry && (
          <SettingSearchItem className={styles.row} testId="connection-parry">
            <div className={styles.rowHead}>
              <span className={styles.rowName}>parry.gg</span>
              {who("parry")}
              {parry ? (
                unlinkButton("parry")
              ) : (
                <Tooltip title={Messages.linkParryHow()} placement="top" disableInteractive={true}>
                  <span className={clsx(styles.quiet, styles.small)} data-testid="link-parry-how">
                    {Messages.link()}
                    <InfoOutlinedIcon style={{ fontSize: 14 }} />
                  </span>
                </Tooltip>
              )}
            </div>
            {/* The parry.gg users who say they are this account, each waiting for its answer: the corner card's
              own two lines, so it reads as the same request and not as a link somebody made. */}
            {(links?.requests ?? []).map((request) => (
              <div key={request.id} className={styles.rowSub} data-testid={`connection-request-${request.id}`}>
                <span className={styles.rowAsk}>
                  <span className={styles.rowAskTitle}>{Messages.linkWithParry()}</span>
                  <span className={styles.rowDim}>
                    {request.name}
                    {request.tournament && ` · ${request.tournament.name}`}
                  </span>
                </span>
                <button type="button" className={clsx(styles.filled, styles.small)} onClick={() => ask(request.id)}>
                  {Messages.view()}
                </button>
              </div>
            ))}
            {(links?.declined ?? 0) > 0 && (
              <div className={styles.rowSub}>
                <Tooltip title={Messages.resetDeclinedTip()} placement="top" disableInteractive={true}>
                  <button
                    type="button"
                    className={styles.textButton}
                    data-testid="reset-declined"
                    onClick={() => setResetting(true)}
                  >
                    {Messages.resetDeclined()}
                  </button>
                </Tooltip>
              </div>
            )}
          </SettingSearchItem>
        )}
      </div>

      {/* (Settings covers the pages that have the popup: it is mounted here too.) */}
      <LinkRequestDialog />

      {/* Unlinking: the careful button is the green one. */}
      <Dialog open={unlinking != null} onClose={() => setUnlinking(null)} maxWidth="xs" fullWidth={true}>
        <div className={styles.ask} data-testid="unlink-dialog">
          <p className={styles.askText}>
            {(tournamentsShown ? Messages.unlinkWarning : Messages.unlinkAsk)(platformName(unlinking ?? "startgg"))}
          </p>
          <div className={styles.askActions}>
            <button type="button" className={styles.filled} onClick={() => setUnlinking(null)}>
              {Messages.cancel()}
            </button>
            <button
              type="button"
              className={styles.outlined}
              disabled={busy}
              data-testid="unlink-confirm"
              onClick={() =>
                void run(async () => {
                  await unlink(unlinking!);
                  setUnlinking(null);
                })
              }
            >
              {Messages.unlink()}
            </button>
          </div>
        </div>
      </Dialog>

      <Dialog open={resetting} onClose={() => setResetting(false)} maxWidth="xs" fullWidth={true}>
        <div className={styles.ask} data-testid="reset-dialog">
          <p className={styles.askText}>{Messages.resetDeclinedAsk()}</p>
          <p className={styles.askSmall}>{Messages.resetDeclinedWhy()}</p>
          <div className={styles.askActions}>
            <button
              type="button"
              className={styles.filled}
              disabled={busy}
              data-testid="reset-yes"
              onClick={() =>
                void run(async () => {
                  await resetDeclined();
                  setResetting(false);
                })
              }
            >
              {Messages.yes()}
            </button>
            <button type="button" className={styles.outlined} onClick={() => setResetting(false)}>
              {Messages.no()}
            </button>
          </div>
        </div>
      </Dialog>
    </SettingGroup>
  );
});
