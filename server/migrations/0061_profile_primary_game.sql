-- The game whose Ranked a player's profile shows first (docs/design/profiles.md §11): its Ranked ladder as
-- `ratings.game` names it (`vbrawl-v4`, `cobalt-1.34`). '' is Project+, every profile's until its player picks
-- another in edit mode. The hover card on the player's name shows this game's rank (the leaderboard's shows the
-- leaderboard's game).

ALTER TABLE profiles ADD COLUMN primary_game text NOT NULL DEFAULT '';
