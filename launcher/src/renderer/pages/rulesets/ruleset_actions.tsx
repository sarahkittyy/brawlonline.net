import type { RulesetView } from "@accounts/types";
import { buildName } from "@common/online_games";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import ContentCopyIcon from "@mui/icons-material/ContentCopy";
import LinkRoundedIcon from "@mui/icons-material/LinkRounded";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React from "react";

import { RulesetBoxMessages } from "@/pages/home/overview/public_rooms/ruleset_box.messages";

import { RulesetsPageMessages as Messages } from "./rulesets_page.messages";
import styles from "./rulesets_page.module.css";

/**
 * A ruleset's code with a copy icon to its left: a click on either copies the code. Inside a row's main button it is
 * a span (a button can't hold a button) that keeps the click from opening the ruleset.
 */
export const CodeCopy = ({
  code,
  onCopy,
  className,
}: {
  code: string;
  onCopy: (text: string) => void;
  className?: string;
}) => {
  const copyIt = (e: React.SyntheticEvent) => {
    e.stopPropagation();
    e.preventDefault();
    onCopy(code);
  };
  return (
    <Tooltip title={Messages.copyCode()}>
      <span
        role="button"
        tabIndex={0}
        className={clsx(styles.codeCopy, className)}
        onClick={copyIt}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            copyIt(e);
          }
        }}
        aria-label={`${Messages.copyCode()} ${code}`}
        data-testid="copy-code"
      >
        <ContentCopyIcon className={styles.codeCopyIcon} />
        <span className={styles.code}>{code}</span>
      </span>
    </Tooltip>
  );
};

/** On the ruleset new rooms use: says so, with an X back to its game's default rules (bug report #1202). */
export const InUse = ({ view, onClear }: { view: RulesetView; onClear: () => void }) => {
  const { game } = view.ruleset;
  const clear = RulesetBoxMessages.clear(game ? buildName(game) ?? game : "P+");
  return (
    <span className={styles.inUse}>
      {Messages.inUse()}
      <Tooltip title={clear}>
        <IconButton size="small" color="inherit" onClick={onClear} aria-label={clear} data-testid="stop-using-ruleset">
          <CloseRoundedIcon fontSize="inherit" />
        </IconButton>
      </Tooltip>
    </span>
  );
};

/** A row's "Copy link", at its right end. */
export const CopyLinkButton = ({ view, onCopy }: { view: RulesetView; onCopy: (text: string) => void }) => (
  <Tooltip title={Messages.copyLink()}>
    <IconButton size="small" onClick={() => onCopy(view.link)} aria-label={Messages.copyLink()} data-testid="copy-link">
      <LinkRoundedIcon fontSize="small" />
    </IconButton>
  </Tooltip>
);

/**
 * An open ruleset's buttons, in one line under its name: its code, Copy link, what only its publisher has
 * (`children`), and Use at the right.
 */
export const RulesetActions = ({
  view,
  inUse,
  onCopy,
  onUse,
  onClear,
  useTestId,
  children,
}: {
  view: RulesetView;
  inUse: boolean;
  onCopy: (text: string) => void;
  onUse: () => void;
  onClear: () => void;
  useTestId: string;
  children?: React.ReactNode;
}) => (
  <div className={styles.viewActions}>
    <CodeCopy code={view.code} onCopy={onCopy} className={styles.headerCode} />
    <Button
      size="small"
      color="secondary"
      variant="outlined"
      startIcon={<LinkRoundedIcon />}
      sx={{ textTransform: "none" }}
      onClick={() => onCopy(view.link)}
    >
      {Messages.copyLink()}
    </Button>
    {children}
    <span className={styles.useAction}>
      {inUse ? (
        <InUse view={view} onClear={onClear} />
      ) : (
        <Button
          size="small"
          color="primary"
          variant="contained"
          disableElevation={true}
          sx={{ textTransform: "none" }}
          onClick={onUse}
          data-testid={useTestId}
        >
          {Messages.forMyRooms()}
        </Button>
      )}
    </span>
  </div>
);
