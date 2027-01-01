import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import SwitchAccountOutlinedIcon from "@mui/icons-material/SwitchAccountOutlined";
import IconButton from "@mui/material/IconButton";
import Popover from "@mui/material/Popover";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useMemo, useState } from "react";

import { ProfileMessages } from "@/components/profile/profile.messages";
import { useAccount } from "@/lib/hooks/use_account";
import { useToasts } from "@/lib/hooks/use_toasts";

import styles from "./sidebar.module.css";

/**
 * Test mode only (staging; never a released launcher): the accounts a staging seeder made
 * (`PPO_TEST_ACCOUNTS`, tools/staging/seed_tournaments.py), each one click away, so one person can be many players
 * (docs/staging.md "Tournaments"). A click opens another launcher as that account, beside this one, in a profile of
 * its own (main/test_instance.ts), so every player has a window.
 */
export const TestAccounts = React.memo(function TestAccounts() {
  const test = window.launcher.bootstrap.testAccounts;
  const { showError } = useToasts();
  const activeEmail = useAccount((s) => s.accounts.find((a) => a.id === s.activeAccountId)?.email);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const shown = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const all = test?.accounts ?? [];
    return needle === ""
      ? all
      : all.filter((a) => `${a.name} ${a.code} ${a.email} ${a.note ?? ""}`.toLowerCase().includes(needle));
  }, [test, query]);
  if (!test || test.accounts.length === 0) {
    return null;
  }

  const become = async (email: string) => {
    if (busy || email === activeEmail) {
      return;
    }
    setBusy(email);
    try {
      await window.launcher.common.openTestAccount(email);
      setAnchor(null);
    } catch (err) {
      showError(err);
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <Tooltip title={ProfileMessages.switchAccount()} placement="top" disableInteractive={true}>
        <IconButton
          size="small"
          className={clsx(styles.foldButton, styles.testAccounts)}
          aria-label={ProfileMessages.switchAccount()}
          data-testid="test-accounts"
          onClick={(e) => setAnchor(e.currentTarget)}
        >
          <SwitchAccountOutlinedIcon fontSize="small" />
        </IconButton>
      </Tooltip>
      <Popover
        open={anchor != null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "top", horizontal: "left" }}
        transformOrigin={{ vertical: "bottom", horizontal: "left" }}
      >
        <div className={styles.testAccountsMenu}>
          <input
            className={styles.testAccountsSearch}
            value={query}
            autoFocus={true}
            spellCheck={false}
            aria-label={ProfileMessages.switchAccount()}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && shown[0]) {
                void become(shown[0].email);
              }
            }}
          />
          <ul>
            {shown.map((account) => (
              <li key={account.email}>
                <button
                  type="button"
                  disabled={busy != null}
                  data-active={account.email === activeEmail ? "" : undefined}
                  data-testid={`test-account-${account.email}`}
                  onClick={() => void become(account.email)}
                >
                  <span className={styles.testAccountName}>{account.name}</span>
                  <span className={styles.testAccountCode}>{account.code}</span>
                  <span className={styles.testAccountNote}>{account.note}</span>
                  {account.email === activeEmail && <CheckRoundedIcon style={{ fontSize: 15 }} />}
                </button>
              </li>
            ))}
          </ul>
        </div>
      </Popover>
    </>
  );
});
