// The cooldown popup, mounted once in app.tsx (Sarah's board, card 1012, 2026-11-29). A player whose
// Ranked sets were cancelled for desyncs against two different opponents in 24 hours gets a 12 hour
// Ranked cooldown, and the server keeps a notice for their launcher (`GET /v1/me/cooldown`). It is
// asked for at login (and at every start, logged in) and again when the server says the account
// changed (the social stream's `account`, sent when such a set is settled). The popup stays until
// the player sends a bug report from it or presses its X, both of which tell the server; closing the
// launcher instead brings it back at the next start.
import log from "electron-log";
import React from "react";

import { BugReportDialog } from "@/app/header/bug_report/bug_report_button";
import { useAccount } from "@/lib/hooks/use_account";
import { useServices } from "@/services";

import { CooldownNoticeDialogView } from "./cooldown_notice_dialog_view";

export const CooldownNoticeDialog = React.memo(function CooldownNoticeDialog() {
  const uid = useAccount((store) => store.user?.uid ?? null);
  const { backendService } = useServices();
  // Asked again only for another account (or the server's word), not when the services change.
  const backend = React.useRef(backendService);
  backend.current = backendService;
  const [open, setOpen] = React.useState(false);
  const [reporting, setReporting] = React.useState(false);

  React.useEffect(() => {
    if (!uid) {
      setOpen(false);
      return;
    }
    let cancelled = false;
    const check = () => {
      backend.current
        .fetchCooldownNotice()
        .then((notice) => {
          if (!cancelled && notice?.reason === "desync") {
            setOpen(true);
          }
        })
        .catch((err: unknown) => log.warn("Could not read the cooldown notice:", err));
    };
    check();
    const off = window.electron.social.onEvent((event) => {
      if (event.type === "account") {
        check();
      }
    });
    return () => {
      cancelled = true;
      off();
    };
  }, [uid]);

  const done = () => {
    setOpen(false);
    setReporting(false);
    backendService.dismissCooldownNotice().catch((err: unknown) => {
      // It shows again at the next start.
      log.warn("Could not dismiss the cooldown notice:", err);
    });
  };

  return (
    <>
      <CooldownNoticeDialogView open={open} onSubmitBugReport={() => setReporting(true)} onClose={done} />
      <BugReportDialog open={open && reporting} onClose={() => setReporting(false)} onSent={done} />
    </>
  );
});
