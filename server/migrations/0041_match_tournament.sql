-- A room's game that was a tournament set's (docs/design/tournaments.md section 10.2): the set's
-- key, `<tournament code>/<event>/<set>`, as mm's rooms have it. The match history names the
-- tournament from it. mm writes it with the row (its INSERT on mm_matches covers new columns).
ALTER TABLE mm_matches ADD COLUMN tournament text NULL;
