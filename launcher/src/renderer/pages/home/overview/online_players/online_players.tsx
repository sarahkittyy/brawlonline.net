import type { TwitchStream } from "@accounts/types";
import { countryName } from "@common/profile";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { SocialPlayer } from "@social/types";
import { clsx } from "clsx";
import React, { useEffect, useMemo, useRef, useState } from "react";

import { Flag } from "@/components/flag/flag";
import { useHasStockIcons } from "@/components/profile/character_icon";
import { AdminMessages } from "@/components/social/admin.messages";
import { AddFriendIcon, FriendsIcon } from "@/components/social/friend_icons";
import { InviteButton, PlayerName } from "@/components/social/invite_button";
import type { PlayerMenuTarget } from "@/components/social/player_menu";
import { PlayerMenu } from "@/components/social/player_menu";
import { SocialMessages as Messages } from "@/components/social/social.messages";
import { TwitchLiveMark } from "@/components/twitch/twitch";
import { useAccount, useIsAdmin } from "@/lib/hooks/use_account";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useRowsShown } from "@/lib/hooks/use_rows_shown";
import { useAdminRefresh } from "@/lib/social/admin_refresh";
import { useFriendsLiveGames } from "@/lib/social/friend_activity";
import { useFriendUids } from "@/lib/social/use_friends";
import { useRoomList } from "@/lib/social/use_room_list";
import { useSocial } from "@/lib/social/use_social";
import { useTwitchStreamMap } from "@/lib/twitch/use_twitch";
import { useServices } from "@/services";
import type { AdminPlayer } from "@/services/backend/types";

import { ContentBlock } from "../content_block/content_block";
import { CountryFilter, countryLabel } from "./country_filter";
import { FriendsList } from "./friends_list";
import { MainSlot } from "./main_slot";
import styles from "./online_players.module.css";

/** The tab shown, remembered on this computer. */
export const TAB_KEY = "ONLINE_PANEL_TAB";
export type PanelTab = "online" | "friends";

/** A name and code, with a friend's glyph after them when there is no main column (no disc). */
const NameCell = ({ player, friend, mark }: { player: SocialPlayer; friend: boolean; mark: boolean }) =>
  friend && mark ? (
    <span className={styles.nameWithMark}>
      <PlayerName player={player} badgePlace="online" />
      <span className={styles.friendAfterName} title={Messages.friend()} data-testid="online-friend">
        <FriendsIcon style={{ fontSize: 13 }} />
      </span>
    </span>
  ) : (
    <PlayerName player={player} badgePlace="online" />
  );

/** How long the search box waits after a key before asking the server (an admin's offline players). */
const ADMIN_SEARCH_DELAY_MS = 300;
/** An admin's offline players are read again this often while the list is shown. */
const ADMIN_PLAYERS_REFRESH_MS = 60_000;

const matches = (p: SocialPlayer, needle: string) =>
  needle === "" || p.displayName.toLowerCase().includes(needle) || p.connectCode.toLowerCase().includes(needle);

/**
 * An admin account's offline players, after the online ones (the server's most recently seen, or those the search
 * finds among every account); none for anyone else.
 */
function useOfflinePlayers(
  enabled: boolean,
  needle: string,
  country: string | null,
  online: SocialPlayer[],
  ownUid?: string,
) {
  const isAdmin = useIsAdmin();
  const { backendService } = useServices();
  const refresh = useAdminRefresh((s) => s.count);
  const [data, setData] = useState<AdminPlayer[] | null>(null);
  const on = isAdmin && enabled;
  // Read a moment after the search's last key, again after an admin change and every minute; the last list stays
  // shown meanwhile (an answer for an older search is dropped).
  useEffect(() => {
    if (!on) {
      setData(null);
      return;
    }
    let alive = true;
    const read = () => {
      backendService
        .adminPlayers(needle || undefined)
        .then((players) => alive && setData(players))
        .catch(() => {
          // Kept as it was: the next read may work.
        });
    };
    const first = setTimeout(read, needle === "" ? 0 : ADMIN_SEARCH_DELAY_MS);
    const every = setInterval(read, ADMIN_PLAYERS_REFRESH_MS);
    return () => {
      alive = false;
      clearTimeout(first);
      clearInterval(every);
    };
  }, [on, needle, refresh, backendService]);
  return useMemo(() => {
    if (!on || !data) {
      return [];
    }
    const onlineUids = new Set(online.map((p) => p.uid));
    return data
      .filter((p) => p.uid !== ownUid && !onlineUids.has(p.uid))
      .map(({ banned, ...p }) => ({ player: p as SocialPlayer, banned }))
      .filter(({ player }) => matches(player, needle) && (!country || player.country === country));
  }, [on, data, online, ownUid, needle, country]);
}

/**
 * The panel under the rating (docs/social-protocol.md, docs/design/friends.md): two tabs, Online
 * and Friends, each with its players online after a green dot; the Friends tab's requests in amber.
 *
 * Online: everyone online in the launcher, the player's friends first (each with the friends glyph
 * on their main's icon, in the dot's place, or after the code without a disc). A name opens a chat
 * tab, the envelope invites, a right click opens the player's menu. With a disc set up, each name
 * has the player's main before it (MainSlot); without one there are no stock icons and the list has
 * no main column. A player's flag sits just left of the envelope, always shown; names that don't
 * fit end in "…", and the list never scrolls sideways. On an admin account, offline players
 * follow the online ones (dimmed, no envelope; banned ones struck through), and the search finds
 * them too.
 *
 * Friends: FriendsList. Its person+ button opens a box for a friend's code under the header.
 *
 * The magnifier opens a search box under the header that filters the tab's list by name or code
 * as you type, and a flag beside it that filters it by country too (Esc or the X closes both).
 */
export const OnlinePlayers = React.memo(function OnlinePlayers({
  trailing,
  className,
}: {
  /** After the header's icons: the players rail's fold button (app/shell/players_rail.tsx). */
  trailing?: React.ReactNode;
  className?: string;
}) {
  const user = useAccount((s) => s.user);
  const hasPlayKey = useAccount((s) => s.userData?.playKey != null);
  const status = useSocial((s) => s.state.status);
  const message = useSocial((s) => s.state.message);
  const online = useSocial((s) => s.state.online);
  const ignored = useSocial((s) => s.state.ignored);
  const friends = useSocial((s) => s.state.friends.friends);
  const incoming = useSocial((s) => s.state.friends.incoming.filter((p) => !s.state.ignored.includes(p.uid)).length);
  const openTab = useSocial((s) => s.openTab);
  const friendUids = useFriendUids();
  const hasStockIcons = useHasStockIcons();
  const streamOf = useTwitchStreamMap();
  const [tab, setTab] = useLocalStorage<PanelTab>(TAB_KEY, "online");
  const [menu, setMenu] = useState<PlayerMenuTarget | null>(null);
  const [searching, setSearching] = useState(false);
  const [adding, setAdding] = useState(false);
  const [query, setQuery] = useState("");
  // The flag picked beside the search box: only the players with it (bug report #1285).
  const [country, setCountry] = useState<string | null>(null);
  const [countriesOpen, setCountriesOpen] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const { query: rooms } = useRoomList();

  const ready = user != null && hasPlayKey && status === "online";
  const friendsTab = tab === "friends";
  const live = useFriendsLiveGames(ready && friendsTab);
  const needle = query.trim().toLowerCase();
  const shown = useMemo(() => {
    const list =
      needle === "" && !country
        ? online
        : online.filter((p) => matches(p, needle) && (!country || p.country === country));
    // Friends first, each part in the list's own (random) order.
    return [...list.filter((p) => friendUids.has(p.uid)), ...list.filter((p) => !friendUids.has(p.uid))];
  }, [online, needle, country, friendUids]);
  const offline = useOfflinePlayers(ready && !friendsTab, needle, country, online, user?.uid);
  const friendsListed = useMemo(() => {
    // An online friend as the online list has them, as the Friends tab shows them.
    const now = new Map(online.map((p) => [p.uid, p]));
    return friends.map((f): SocialPlayer => now.get(f.uid) ?? f);
  }, [friends, online]);
  const friendsOnline = online.filter((p) => friendUids.has(p.uid)).length;
  // The rows drawn: a step at a time as the list is scrolled down (with hundreds online, every row was drawn on every
  // page), from the top again for another search or tab.
  const rows = useRowsShown(shown.length + offline.length, { reset: `${tab}:${country}:${needle}` });
  const offlineShown = Math.max(0, rows.shown - shown.length);

  const closeSearch = () => {
    setSearching(false);
    setQuery("");
    setCountry(null);
    setCountriesOpen(false);
    inputRef.current?.blur();
  };

  const switchTab = (next: PanelTab) => {
    setTab(next);
    if (next === "online") {
      setAdding(false);
    }
  };

  const heading = (
    <>
      <div className={styles.tabs} role="tablist">
        {(["online", "friends"] as const).map((t) => (
          <button
            key={t}
            type="button"
            role="tab"
            className={styles.tab}
            aria-selected={tab === t}
            data-active={tab === t ? "true" : undefined}
            data-testid={`online-tab-${t}`}
            onClick={() => switchTab(t)}
          >
            <span className={styles.tabLabel}>{t === "online" ? Messages.online() : Messages.friends()}</span>
            {ready && (
              <span
                className={styles.tabCount}
                title={Messages.playersOnline(t === "online" ? online.length : friendsOnline)}
              >
                {t === "online" ? online.length : friendsOnline}
              </span>
            )}
            {t === "friends" && ready && incoming > 0 && (
              <span className={styles.badge} data-testid="friends-requests-badge">
                {incoming}
              </span>
            )}
          </button>
        ))}
      </div>
      {(ready || trailing) && (
        <div className={styles.headIcons}>
          {ready && (
            <Tooltip
              title={
                searching ? Messages.closeSearch() : friendsTab ? Messages.searchFriends() : Messages.searchOnline()
              }
              placement="top"
              disableInteractive={true}
            >
              <IconButton
                size="small"
                aria-label={searching ? Messages.closeSearch() : Messages.searchOnline()}
                className={clsx(styles.iconButton, searching && styles.iconButtonOn)}
                data-testid="online-search-toggle"
                // Keeps the box focused, so its blur (closing an empty search) doesn't race this click.
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  if (searching) {
                    closeSearch();
                  } else {
                    setAdding(false);
                    setSearching(true);
                    requestAnimationFrame(() => inputRef.current?.focus());
                  }
                }}
              >
                {searching ? <CloseRoundedIcon fontSize="small" /> : <SearchRoundedIcon fontSize="small" />}
              </IconButton>
            </Tooltip>
          )}
          {ready && friendsTab && (
            <Tooltip
              title={adding ? Messages.closeAddFriend() : Messages.addFriendByCode()}
              placement="top"
              disableInteractive={true}
            >
              <IconButton
                size="small"
                aria-label={Messages.addFriendByCode()}
                className={clsx(styles.iconButton, adding && styles.iconButtonOn)}
                data-testid="friends-add-toggle"
                onClick={() => {
                  if (!adding) {
                    closeSearch();
                  }
                  setAdding(!adding);
                }}
              >
                <AddFriendIcon fontSize="small" />
              </IconButton>
            </Tooltip>
          )}
          {trailing}
        </div>
      )}
    </>
  );

  const toolbar = !ready ? undefined : searching ? (
    <div className={styles.boxLine} style={{ width: "100%" }}>
      <input
        ref={inputRef}
        className={styles.box}
        type="text"
        value={query}
        placeholder={friendsTab ? Messages.searchFriends() : Messages.searchOnline()}
        aria-label={friendsTab ? Messages.searchFriends() : Messages.searchOnline()}
        spellCheck={false}
        data-testid="online-search"
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            closeSearch();
          }
        }}
        onBlur={(e) => {
          // (Not for the flag beside it, nor its menu.)
          const toFlag = countriesOpen || e.currentTarget.parentElement?.contains(e.relatedTarget);
          if (query.trim() === "" && !country && !toFlag) {
            setSearching(false);
          }
        }}
      />
      <CountryFilter
        players={friendsTab ? friendsListed : online}
        picked={country}
        onPick={setCountry}
        open={countriesOpen}
        onOpenChange={setCountriesOpen}
      />
    </div>
  ) : friendsTab && adding ? (
    <AddFriendBox onClose={() => setAdding(false)} />
  ) : undefined;

  return (
    <div className={styles.block}>
      <ContentBlock fill={true} heading={heading} toolbar={toolbar} content={renderBody()} className={className} />
      <PlayerMenu target={menu} onClose={() => setMenu(null)} />
    </div>
  );

  function renderBody() {
    if (!user) {
      return <p className={styles.notice}>{Messages.loggedOut()}</p>;
    }
    if (!hasPlayKey) {
      return <p className={styles.notice}>{Messages.setUpOnline()}</p>;
    }
    if (status !== "online") {
      return <p className={styles.notice}>{status === "off" && message ? message : Messages.connecting()}</p>;
    }
    if (friendsTab) {
      return (
        <FriendsList
          needle={needle}
          country={country}
          rawQuery={query}
          hasStockIcons={hasStockIcons}
          rooms={rooms.data}
          live={live.data?.games}
          onMenu={setMenu}
        />
      );
    }
    if (online.length === 0 && offline.length === 0) {
      return <p className={styles.notice}>{Messages.nobodyOnline()}</p>;
    }
    if (shown.length === 0 && offline.length === 0) {
      return (
        <p className={styles.notice}>
          {Messages.noOnlineMatch([query.trim(), country && countryLabel(country)].filter(Boolean).join(", "))}
        </p>
      );
    }
    return (
      <ul className={styles.list} data-testid="online-players">
        {shown.slice(0, rows.shown).map((player) => (
          <li key={player.uid}>
            <OnlineRow
              player={player}
              friend={friendUids.has(player.uid)}
              ignored={ignored.includes(player.uid)}
              hasStockIcons={hasStockIcons}
              stream={streamOf.get(player.uid)}
              openTab={openTab}
              onMenu={setMenu}
            />
          </li>
        ))}
        {offlineShown > 0 && (
          <li className={styles.offlineHeader} data-testid="online-offline-header">
            {AdminMessages.offline()}
          </li>
        )}
        {offline.slice(0, offlineShown).map(({ player, banned }) => (
          <li key={player.uid}>
            <div
              role="button"
              tabIndex={0}
              className={clsx(styles.row, styles.offline, banned && styles.banned)}
              data-offline=""
              onClick={() => openTab(player.uid, true, player)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  openTab(player.uid, true, player);
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ player, x: e.clientX, y: e.clientY });
              }}
            >
              {hasStockIcons && <MainSlot main={player.main} />}
              <PlayerName player={player} badgePlace="online" />
              {player.country && (
                <span className={styles.flag}>
                  <Flag code={player.country} height={12} title={countryName(player.country)} />
                </span>
              )}
            </div>
          </li>
        ))}
        {/* The rows left out come as this marker nears the view (useRowsShown). */}
        {rows.shown < shown.length + offline.length && (
          <li ref={rows.marker} className={styles.more} aria-hidden={true} />
        )}
      </ul>
    );
  }
});

/**
 * A player online, drawn again only when what it shows changes (the social store keeps an unchanged player's object):
 * with hundreds online, every player's change used to draw every row again (bug reports #629 and #632).
 */
const OnlineRow = React.memo(function OnlineRow({
  player,
  friend,
  ignored,
  hasStockIcons,
  stream,
  openTab,
  onMenu,
}: {
  player: SocialPlayer;
  friend: boolean;
  ignored: boolean;
  hasStockIcons: boolean;
  stream: TwitchStream | undefined;
  openTab: (uid: string, expand: boolean) => void;
  onMenu: (target: PlayerMenuTarget) => void;
}) {
  return (
    <div
      role="button"
      tabIndex={0}
      className={clsx(styles.row, ignored && styles.ignored)}
      data-friend={friend ? "" : undefined}
      onClick={() => openTab(player.uid, true)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          openTab(player.uid, true);
        }
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onMenu({ player, x: e.clientX, y: e.clientY });
      }}
    >
      {hasStockIcons && (
        <MainSlot main={player.main} icon={player.mainIcon} iconLabel={player.mainIconLabel} friend={friend} />
      )}
      <NameCell player={player} friend={friend} mark={!hasStockIcons} />
      <TwitchLiveMark stream={stream} className={styles.twitch} />
      {player.country && (
        <span className={styles.flag}>
          <Flag code={player.country} height={12} title={countryName(player.country)} />
        </span>
      )}
      <InviteButton player={player} className={player.country || stream ? styles.afterFlag : undefined} />
    </div>
  );
});

/**
 * The Friends tab's box for a friend's code (or profile link), under the header: Send asks them;
 * what happened shows under it. The person+ button or Esc closes it.
 */
const AddFriendBox = ({ onClose }: { onClose: () => void }) => {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  useEffect(() => inputRef.current?.focus(), []);

  const send = async () => {
    const typed = code.trim();
    if (!typed || busy) {
      return;
    }
    setBusy(true);
    try {
      const r = await window.launcher.social.sendFriendRequest(typed);
      if (!r.ok) {
        setResult({ ok: false, text: r.message });
        return;
      }
      setCode("");
      setResult({
        ok: true,
        text:
          r.status === "friends"
            ? Messages.friendsWith(r.player.displayName)
            : Messages.requestSentTo(r.player.displayName, r.player.connectCode),
      });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={styles.boxRow} data-testid="friends-add-box">
      <div className={styles.boxLine}>
        <input
          ref={inputRef}
          className={styles.box}
          type="text"
          value={code}
          placeholder={Messages.codePlaceholder()}
          aria-label={Messages.addFriendByCode()}
          spellCheck={false}
          maxLength={200}
          data-testid="friends-add-code"
          onChange={(e) => {
            setCode(e.target.value);
            setResult(null);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              void send();
            } else if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            }
          }}
        />
        <Button
          variant="contained"
          size="small"
          disabled={busy || code.trim() === ""}
          data-testid="friends-add-send"
          onClick={() => void send()}
        >
          {Messages.send()}
        </Button>
        <IconButton size="small" aria-label={Messages.closeAddFriend()} className={styles.iconButton} onClick={onClose}>
          <CloseRoundedIcon fontSize="small" />
        </IconButton>
      </div>
      {result && (
        <span className={result.ok ? styles.boxOk : styles.boxError} data-testid="friends-add-result">
          {result.text}
        </span>
      )}
    </div>
  );
};
