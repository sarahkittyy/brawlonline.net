import type { EmptyPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { GamesTable } from "./games_table";

/** The games table the app plays from (its start waits a few seconds for the server's): `ppo_accounts::games_table`. */
export const ipc_gamesTableGet = makeEndpoint.main("gamesTable_get", <EmptyPayload>_, <GamesTable>_);

// Events

/** The app put a new games table in place (the server's changed). */
export const ipc_gamesTableChanged = makeEndpoint.renderer("games_table", <GamesTable>_);
