-- Ranked per game (docs/design/pplus-mods.md §8): a mod of P+ that plays Ranked (mm's
-- config/games.json `modes`) has a rating, tiers, placement and leaderboard of its own. Its id is
-- mm's id of the build (`cobalt-1.34`), as in mm_matches.game; '' is Project+, so every row before
-- this is P+'s and stays as it is.

ALTER TABLE ratings ADD COLUMN game text NOT NULL DEFAULT '';
ALTER TABLE ratings DROP CONSTRAINT ratings_pkey;
ALTER TABLE ratings ADD PRIMARY KEY (uid, game);
DROP INDEX IF EXISTS ratings_rating_idx;
CREATE INDEX ratings_rating_idx ON ratings (game, rating DESC);
DROP INDEX IF EXISTS ratings_leaderboard_idx;
CREATE INDEX ratings_leaderboard_idx ON ratings (game, rating DESC, uid) WHERE sets_played > 0;

-- A set's rating change is of its match's game (mm_matches.game, '' for every set before this).
ALTER TABLE rating_events ADD COLUMN game text NOT NULL DEFAULT '';
UPDATE rating_events e SET game = m.game FROM mm_matches m WHERE m.match_id = e.match_id AND m.game <> '';
DROP INDEX IF EXISTS rating_events_uid_idx;
CREATE INDEX rating_events_uid_idx ON rating_events (uid, game, created_at);

-- mm reads a player's rating of the game a ticket is for.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        GRANT SELECT (game) ON ratings TO pp_mm;
    END IF;
END
$$;
