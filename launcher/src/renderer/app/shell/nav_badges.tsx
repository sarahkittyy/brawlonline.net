import { useRoomsFeed } from "@/lib/social/feeds";
import { useGlobalUnread } from "@/lib/social/global_chat_seen";
import { useRoomList } from "@/lib/social/use_room_list";
import { useLiveGames } from "@/lib/spectate/use_spectate";

import { NavBadge } from "./sidebar";

/** Away from their pages the sidebar's counts are read slowly; their own pages poll faster (the query is shared). */
const BADGE_POLL_MS = 20_000;

/** Other Games' public rooms. */
export const OtherGamesBadge = () => {
  const count = useRoomList(BADGE_POLL_MS).query.data?.modRooms?.length;
  return count ? <NavBadge>{count}</NavBadge> : null;
};

/** Spectate's live games count after a red dot. */
export const SpectateBadge = () => {
  // The room list feed counts them (feeds.ts); without it the live games are read for their count.
  const feed = useRoomsFeed();
  const fed = useRoomList(BADGE_POLL_MS).query.data?.liveGames;
  const polled = useLiveGames(BADGE_POLL_MS, { feed: false, enabled: !feed }).query.data?.games.length;
  const count = feed ? fed : polled;
  if (!count) {
    return null;
  }
  return <NavBadge live={true}>{count}</NavBadge>;
};

/** Unread Global Chat message count for the standalone Chat tab. */
export const ChatBadge = () => {
  const unread = useGlobalUnread();
  if (!unread) {
    return null;
  }
  return <NavBadge>{unread}</NavBadge>;
};
