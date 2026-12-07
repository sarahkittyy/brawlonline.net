-- The Ranked ladder a match counts on (mm's config/games.json `ladder`, tools/games/games.py keeps every release of a
-- catalog mod): a new release of a mod is a new build (`game`, another id) that carries on its older release's
-- ratings, tiers and leaderboard, so `ratings.game` and `rating_events.game` take the ladder. '' for P+ and for every
-- match before this, whose ladder is their game.

ALTER TABLE mm_matches ADD COLUMN ladder text NOT NULL DEFAULT '';
