-- A search of several games from the launcher (docs/design/every-game.md §5, Sarah's board, 2026-12-07: "i like
-- (a), where you just wait in the launcher and you're brought into the first game that succeeds"): accounts pairs
-- two launchers' searches whose games meet and writes the pair here; each launcher then starts that game's search,
-- and mm, which reads new rows every second, pairs the two with each other first (a reserved pair).
-- `game` is mm's id of the build ('' for Project+), `mode` 'unranked' or 'ranked'.

CREATE TABLE search_pairs (
    id         BIGSERIAL PRIMARY KEY,
    uid_a      UUID NOT NULL REFERENCES users(uid) ON DELETE CASCADE,
    uid_b      UUID NOT NULL REFERENCES users(uid) ON DELETE CASCADE,
    mode       TEXT NOT NULL,
    game       TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX search_pairs_created ON search_pairs (created_at);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        GRANT SELECT ON search_pairs TO pp_mm;
    END IF;
END
$$;
