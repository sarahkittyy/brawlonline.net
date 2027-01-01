import LoginRoundedIcon from "@mui/icons-material/LoginRounded";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useLayoutEffect, useRef, useState } from "react";

import { PageButton } from "@/app/controller/controller_hints";
import { HeaderMessages } from "@/app/header/header.messages";
import { UserMenu } from "@/app/header/user_menu/user_menu";
import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import { useToasts } from "@/lib/hooks/use_toasts";
import { CalledSets } from "@/pages/tournaments/called_box";

import { QueueBox } from "./queue_box";
import type { NavItem } from "./sidebar";
import {
  AdminButton,
  LogoButton,
  NavLink,
  PlayDialogs,
  SetupStatus,
  Tools,
  ToolsMenu,
  TournamentsLink,
  useNavIndicator,
  useShownPages,
} from "./sidebar";
import styles from "./sidebar.module.css";

/** Narrower than this, the tools are one menu button, as in a short folded sidebar. */
const ALL_TOOLS_WIDTH = 960;

/**
 * Controller mode's sidebar (docs/design/controller-mode.md): the same pages, search, player's card and tools as the
 * folded sidebar, in one round-ended bar under the page. It has a line of its own, so it covers nothing of the page.
 * It carries the sidebar's test id: what looks for the pages' list (the controller's moves, the version label) finds it.
 */
export const PageBar = ({ items }: { items: readonly NavItem[] }) => {
  const openLogin = useLoginModal((store) => store.openModal);
  const { open: openSettings } = useSettingsModal();
  const currentUser = useAccount((store) => store.user);
  const { showError } = useToasts();
  const { navRef, indicatorRef } = useNavIndicator(true);
  const pages = useShownPages(items);
  const rowRef = useRef<HTMLDivElement>(null);
  const [narrow, setNarrow] = useState(false);

  useLayoutEffect(() => {
    const row = rowRef.current;
    if (!row || typeof ResizeObserver === "undefined") {
      return;
    }
    const check = () => setNarrow(row.clientWidth < ALL_TOOLS_WIDTH);
    check();
    const observer = new ResizeObserver(check);
    observer.observe(row);
    return () => observer.disconnect();
  }, []);

  return (
    <div ref={rowRef} className={styles.barRow}>
      <aside className={clsx(styles.folded, styles.bar)} data-testid="sidebar" data-bar="">
        <LogoButton folded={true} />
        <SetupStatus folded={true} />
        <span className={styles.barLine} />
        <PageButton action="prevPage" />
        <nav ref={navRef} className={styles.nav} data-indicator="">
          <span ref={indicatorRef} className={styles.indicator} aria-hidden="true" />
          {pages.map((item) => (
            <NavLink key={item.subpath} item={item} folded={true} inBar={true} />
          ))}
          <TournamentsLink folded={true} inBar={true} />
          <AdminButton folded={true} inBar={true} />
        </nav>
        <PageButton action="nextPage" />
        <span className={styles.barLine} />
        <CalledSets folded={true} />
        <QueueBox folded={true} />
        {narrow ? (
          <ToolsMenu openSettings={() => openSettings()} />
        ) : (
          <div className={styles.tools}>
            <Tools openSettings={() => openSettings()} />
          </div>
        )}
        {currentUser ? (
          <UserMenu user={currentUser} handleError={showError} variant="folded" />
        ) : (
          <Tooltip title={HeaderMessages.logIn()} placement="top" disableInteractive={true}>
            <IconButton className={styles.logInIcon} aria-label={HeaderMessages.logIn()} onClick={openLogin}>
              <LoginRoundedIcon />
            </IconButton>
          </Tooltip>
        )}
        <PlayDialogs />
      </aside>
    </div>
  );
};
