import { useEffect, useMemo } from "react";
import { create } from "zustand";

import { useSocial } from "./use_social";

/**
 * The newest global chat line the player has had in view (docs/design/global-chat.md): lines after it count as unread
 * while the chat or the players rail is folded. null until the first lines arrive, which count as seen.
 */
export const useGlobalChatSeen = create<{ seenId: number | null; see: (id: number) => void }>((set) => ({
  seenId: null,
  see: (id) => set((s) => (s.seenId !== null && s.seenId >= id ? s : { seenId: id })),
}));

/** The newest line's id, 0 without one. */
export function useNewestGlobalId(): number {
  return useSocial((s) => {
    const lines = s.state.globalChat?.lines ?? [];
    for (let i = lines.length - 1; i >= 0; i--) {
      if (lines[i].id > 0) {
        return lines[i].id;
      }
    }
    return 0;
  });
}

/** Lines from others (ignored players left out) the player hasn't had in view. */
export function useGlobalUnread(): number {
  const lines = useSocial((s) => s.state.globalChat?.lines);
  const ignored = useSocial((s) => s.state.ignored);
  const you = useSocial((s) => s.state.you);
  const seenId = useGlobalChatSeen((s) => s.seenId);
  const newest = useNewestGlobalId();
  // What was there when the chat first arrived (the server's last lines) isn't news.
  useEffect(() => {
    if (seenId === null && newest > 0) {
      useGlobalChatSeen.getState().see(newest);
    }
  }, [seenId, newest]);
  return useMemo(() => {
    if (seenId === null || !lines) {
      return 0;
    }
    const hidden = new Set(ignored);
    return lines.filter((l) => l.id > seenId && l.author.uid !== you && !hidden.has(l.author.uid)).length;
  }, [lines, ignored, you, seenId]);
}
