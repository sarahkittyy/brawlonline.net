import { PPLUS_DOJO_URL } from "@common/product";
import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";

import { DojoMessages as Messages } from "./dojo_page.messages";
import styles from "./dojo_page.module.css";

/**
 * P+ Dojo (common/product.ts), a player's own frame data site, in a frame: the site as it is, nothing of it here.
 * Opened by the second part of Project+'s chip on Play.
 *
 * It is another's site, so its frame may run its scripts, keep its own storage, and open links (in the player's
 * browser: window.rs `on_new_window`), and nothing else: it can't move the launcher's page elsewhere or download files,
 * and the launcher's bridge is not in it (window.rs `initialization_script`).
 */
export const DojoPage = React.memo(function DojoPage() {
  const navigate = useNavigate();
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<"loading" | "loaded" | "failed">("loading");
  // A frame says "load" for an address it could not reach too (and WebView2 leaves it empty, with no error page), so
  // the site is asked beside it.
  useEffect(() => {
    const asked = new AbortController();
    setState("loading");
    fetch(PPLUS_DOJO_URL, { mode: "no-cors", cache: "no-store", signal: asked.signal }).catch(() => {
      if (!asked.signal.aborted) {
        setState("failed");
      }
    });
    return () => asked.abort();
  }, [attempt]);
  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <Tooltip title={Messages.back()}>
          <IconButton onClick={() => navigate(-1)} aria-label={Messages.back()} data-testid="dojo-back">
            <ArrowBackIcon />
          </IconButton>
        </Tooltip>
        <h1 className={styles.title}>{Messages.title()}</h1>
        <Tooltip title={Messages.openInBrowser()}>
          <IconButton
            onClick={() => void window.launcher.shell.openExternal(PPLUS_DOJO_URL)}
            aria-label={Messages.openInBrowser()}
            data-testid="dojo-browser"
          >
            <OpenInNewIcon />
          </IconButton>
        </Tooltip>
      </div>
      <div className={styles.body}>
        {state === "failed" ? (
          <Button variant="contained" onClick={() => setAttempt((n) => n + 1)} data-testid="dojo-retry">
            {Messages.retry()}
          </Button>
        ) : (
          <>
            {state === "loading" && <CircularProgress color="inherit" />}
            <iframe
              key={attempt}
              className={clsx(styles.frame, state === "loaded" && styles.loaded)}
              src={PPLUS_DOJO_URL}
              title={Messages.title()}
              sandbox="allow-scripts allow-same-origin allow-forms allow-popups"
              onLoad={() => setState((was) => (was === "failed" ? was : "loaded"))}
              data-testid="dojo-frame"
            />
          </>
        )}
      </div>
    </div>
  );
});
