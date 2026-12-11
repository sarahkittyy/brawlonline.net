-- Ranked K by evidence (common::ranked::set_weight, 2026-12-11): K falls with how many sets' worth of evidence a
-- player's rated sets add up to, an even set counting 1 and a lopsided one less, instead of with the set count.
-- ratings.settled is that sum; NULL for a player whose every set was rated before this, when each counted 1, so it
-- reads as sets_played. rating_events.settled_before is the player's settled before the set; NULL marks a set
-- rated under the old rule, which pp-admin ranked void replays as such.
ALTER TABLE ratings ADD COLUMN settled double precision NULL;
ALTER TABLE rating_events ADD COLUMN settled_before double precision NULL;
