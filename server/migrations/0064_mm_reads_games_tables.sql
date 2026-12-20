-- mm reads the published games tables every 30 s (0063_games_tables.sql, common::db::latest_games_table), but 0063
-- granted its role nothing, so production's mm logged "permission denied for table games_tables" at every read and
-- would have kept its built-in table after a `pp-admin games publish` while launchers got the new one (GET /v1/games).
-- Production was granted by hand on 2026-12-19; this makes it so everywhere else. Read only: publishing is pp-admin's.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        GRANT SELECT ON games_tables TO pp_mm;
    END IF;
END
$$;
