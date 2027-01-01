import type { SocialNotice } from "@social/types";
import { useMemo } from "react";
import { create } from "zustand";
import { persist } from "zustand/middleware";

import { useSocial } from "./use_social";

/** More than the server shows at once by far (each for a day, one player's for a week). */
const MAX_CLOSED = 100;

/** The notifications closed on this PC, by id, so that a restart of the launcher doesn't show them again. */
export const useClosedNotices = create<{ closed: number[] }>()(
  persist(() => ({ closed: [] as number[] }), { name: "closed-notices" }),
);

export const closeNotice = (id: number) =>
  useClosedNotices.setState(({ closed }) =>
    closed.includes(id) ? { closed } : { closed: [...closed, id].slice(-MAX_CLOSED) },
  );

const NONE: SocialNotice[] = [];

/** The notifications to every launcher that the player hasn't closed, the oldest first. */
export function useOpenNotices(): SocialNotice[] {
  const notices = useSocial((s) => s.state.notices) ?? NONE;
  const closed = useClosedNotices((s) => s.closed);
  return useMemo(() => notices.filter((n) => !closed.includes(n.id)), [notices, closed]);
}
