import type { RulesetView } from "@accounts/types";
import type { OnlineGame } from "@common/online_games";
import { buildName, PPLUS_ONLINE_GAME } from "@common/online_games";
import { parseRulesetRef } from "@common/ruleset_links";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import ChevronRightRoundedIcon from "@mui/icons-material/ChevronRightRounded";
import ButtonBase from "@mui/material/ButtonBase";
import CircularProgress from "@mui/material/CircularProgress";
import InputAdornment from "@mui/material/InputAdornment";
import Popover from "@mui/material/Popover";
import TextField from "@mui/material/TextField";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import React, { useState } from "react";
import { useNavigate } from "react-router-dom";

import { useAccount } from "@/lib/hooks/use_account";
import {
  recentRulesetsKey,
  rulesetForGame,
  rulesetTitle,
  useRememberedRuleset,
} from "@/lib/rulesets/use_remembered_ruleset";
import { RulesetBoxMessages as Messages } from "@/pages/home/overview/public_rooms/ruleset_box.messages";
import { RulesetsPageMessages } from "@/pages/rulesets/rulesets_page.messages";
import { useServices } from "@/services";

import styles from "./ruleset_menu.module.css";

/**
 * The menu of the ruleset button left of Create room: a box for a ruleset's code or link (taken as soon as it is
 * whole), the account's latest rulesets of `game`, that game's default rules, and the Rulesets page. Picking one makes
 * it the ruleset new rooms start with.
 */
export const RulesetMenu = ({
  anchor,
  game,
  onClose,
}: {
  anchor: HTMLElement | null;
  game: OnlineGame;
  onClose: () => void;
}) => (
  <Popover
    open={anchor !== null}
    anchorEl={anchor}
    onClose={onClose}
    anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
    transformOrigin={{ vertical: "top", horizontal: "left" }}
    data-testid="ruleset-menu"
  >
    <MenuBody game={game} onClose={onClose} />
  </Popover>
);

const MenuBody = ({ game, onClose }: { game: OnlineGame; onClose: () => void }) => {
  const { backendService } = useServices();
  const uid = useAccount((s) => s.user?.uid);
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const { ruleset: remembered, setRemembered } = useRememberedRuleset();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const recent = useQuery({
    queryKey: recentRulesetsKey(uid),
    queryFn: () => backendService.fetchRecentRulesets(),
    enabled: uid != null,
    retry: false,
  });

  const current = rulesetForGame(remembered, game.id);
  const recents: RulesetView[] = (recent.data ?? []).filter((r) => rulesetForGame(r, game.id));
  const rows = current && !recents.some((r) => r.code === current.code) ? [current, ...recents] : recents;

  const pick = async (code: string | null) => {
    if (code === (current?.code ?? null)) {
      onClose();
      return;
    }
    setBusy(true);
    setError(null);
    try {
      if (code) {
        // Another game's would be remembered, but this game's rooms wouldn't use it.
        const view = await queryClient.fetchQuery({
          queryKey: ["ruleset", code],
          queryFn: () => backendService.fetchRuleset(code),
          staleTime: Infinity,
        });
        if (!rulesetForGame(view, game.id)) {
          const other = view.ruleset.game || PPLUS_ONLINE_GAME;
          setError(Messages.otherGame(buildName(other) ?? other));
          return;
        }
      }
      await setRemembered(code);
      onClose();
    } catch (err) {
      const status = (err as { status?: number })?.status;
      setError(status === 404 ? Messages.unknownCode() : err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={styles.menu}>
      <TextField
        size="small"
        hiddenLabel={true}
        fullWidth={true}
        autoFocus={true}
        value={text}
        placeholder={Messages.codeOrLink()}
        disabled={busy}
        error={error !== null}
        helperText={error}
        inputProps={{
          maxLength: 200,
          spellCheck: false,
          "aria-label": Messages.codeOrLink(),
          "data-testid": "ruleset-code",
        }}
        InputProps={{
          endAdornment: busy && (
            <InputAdornment position="end">
              <CircularProgress color="inherit" size={14} />
            </InputAdornment>
          ),
        }}
        onChange={(e) => {
          setText(e.target.value);
          setError(null);
          const code = parseRulesetRef(e.target.value);
          if (code) {
            void pick(code);
          }
        }}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || !text.trim()) {
            return;
          }
          const code = parseRulesetRef(text);
          if (code) {
            void pick(code);
          } else {
            setError(Messages.notACode());
          }
        }}
      />
      <div className={styles.rows}>
        {rows.map((r) => (
          <Row
            key={r.code}
            picked={current?.code === r.code}
            disabled={busy}
            onClick={() => void pick(r.code)}
            title={rulesetTitle(r)}
            testId={`ruleset-recent-${r.code}`}
          >
            {r.ruleset.name} v{r.ruleset.version}{" "}
            {r.ruleset.by && <span className={styles.by}>{RulesetsPageMessages.by(r.ruleset.by)}</span>}
          </Row>
        ))}
      </div>
      <Row picked={!current} disabled={busy} onClick={() => void pick(null)} testId="ruleset-clear">
        {Messages.clear(game.id === PPLUS_ONLINE_GAME ? "P+" : game.name)}
      </Row>
      <ButtonBase
        className={styles.page}
        onClick={() => {
          onClose();
          navigate("/main/rulesets");
        }}
        data-testid="ruleset-menu-page"
      >
        {RulesetsPageMessages.rulesets()}
        <ChevronRightRoundedIcon fontSize="small" />
      </ButtonBase>
    </div>
  );
};

const Row = ({
  picked,
  disabled,
  onClick,
  title,
  testId,
  children,
}: {
  picked: boolean;
  disabled: boolean;
  onClick: () => void;
  title?: string;
  testId: string;
  children: React.ReactNode;
}) => (
  <ButtonBase
    className={styles.row}
    aria-pressed={picked}
    disabled={disabled}
    onClick={onClick}
    title={title}
    data-testid={testId}
  >
    <span className={styles.check}>{picked && <CheckRoundedIcon fontSize="small" />}</span>
    <span className={styles.name}>{children}</span>
  </ButtonBase>
);
