import { useCallback } from "react";
import { useNavigate } from "react-router-dom";

import { showBetaPopup } from "./beta";
import { useTournaments } from "./use_tournaments";

/** Whether tournaments are there for this player, asked first when the launcher does not know yet. */
async function tournamentsThere(): Promise<boolean> {
  if (useTournaments.getState().list == null) {
    await useTournaments.getState().refreshList();
  }
  // (No answer: the page says what is wrong.)
  return useTournaments.getState().list?.visible !== false;
}

/** Opens a tournament's page (`search`: its event and set), or says that tournaments are in beta. */
export function useOpenTournament(): (code: string, search?: Record<string, string | number>) => Promise<void> {
  const navigate = useNavigate();
  return useCallback(
    async (code, search = {}) => {
      if (!(await tournamentsThere())) {
        showBetaPopup("private");
        return;
      }
      const query = new URLSearchParams(Object.entries(search).map(([k, v]) => [k, String(v)])).toString();
      navigate(`/main/tournaments/${code}${query ? `?${query}` : ""}`);
    },
    [navigate],
  );
}
