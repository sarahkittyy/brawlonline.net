-- A room set's games (bug report #387, 2026-11-28): every game of a room's best-of set carries the
-- set's id (its first game's match id) and its best-of, so Match history shows the set as one row,
-- apart from the single games played before and after it in the same room. NULL for a single
-- game and for games from before this.
--
-- pp_mm's table-level INSERT on mm_matches (0005_mm_grants.sql) covers the new columns.

ALTER TABLE mm_matches
    ADD COLUMN room_set_id      text     NULL,
    ADD COLUMN room_set_best_of smallint NULL;
