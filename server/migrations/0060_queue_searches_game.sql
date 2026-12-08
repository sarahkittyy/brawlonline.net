-- Each search's game (docs/design/every-game.md): mm's id of the build its ticket was for (`cobalt-1.34`), as in
-- mm_matches.game, and its Ranked ladder, as in mm_matches.ladder, which stays the same across a mod's releases. ''
-- is Project+, so every row before this is P+'s. The launcher's ETA is P+'s searches alone, and `pp-admin stats
-- --game` shows another game's.

ALTER TABLE queue_searches ADD COLUMN game text NOT NULL DEFAULT '';
ALTER TABLE queue_searches ADD COLUMN ladder text NOT NULL DEFAULT '';
