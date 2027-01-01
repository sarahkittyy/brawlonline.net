import React, { useEffect } from "react";
import { Navigate, Route, Routes } from "react-router-dom";

import { showBetaPopup } from "@/lib/tournaments/beta";
import { owesCheckIn } from "@/lib/tournaments/news";
import { calledSets, useTournaments } from "@/lib/tournaments/use_tournaments";

import { TournamentList } from "./tournament_list";
import { TournamentRoute } from "./tournament_view";
import styles from "./tournaments.module.css";

/**
 * Tournaments (docs/design/tournaments-ui.md): the list at `/main/tournaments`, one tournament at
 * `/main/tournaments/<code>`.
 */
export const TournamentsPage = React.memo(function TournamentsPage() {
  // Not in the closed beta (or not any more): the server answers nothing here, and the player hears why.
  const hidden = useTournaments((s) => s.list?.visible === false);
  useEffect(() => {
    if (hidden) {
      showBetaPopup("private");
    }
  }, [hidden]);
  if (hidden) {
    return <Navigate to="/main/play" replace={true} />;
  }
  return (
    <Routes>
      <Route path=":code/*" element={<TournamentRoute />} />
      <Route path="*" element={<TournamentList />} />
    </Routes>
  );
});

/** The sidebar's mark on Tournaments: a dot while one of the player's sets is called, or they have to check in. */
export const TournamentsBadge = () => {
  const due = useTournaments(
    (s) =>
      calledSets(s.reads).length > 0 ||
      (s.list?.mine.some((t) => t.state === "open" && t.events.some(owesCheckIn)) ?? false),
  );
  return due ? <span className={styles.navDot} data-testid="tournaments-called-dot" /> : null;
};
