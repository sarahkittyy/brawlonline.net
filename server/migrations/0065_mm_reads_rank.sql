-- mm reads each player's held rank (ratings.rank) for the badge on Ranked's stage select (common::db's account
-- lookup, card 2177), but its role was granted only some of ratings' columns (0005, 0056), so production's mm failed
-- every account lookup with "permission denied for table ratings" after the 2026-12-20 deploy and refused every
-- player until the column was granted by hand at 11:01 UTC. This makes it so everywhere else.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        GRANT SELECT (rank) ON ratings TO pp_mm;
    END IF;
END
$$;
