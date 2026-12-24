-- The part of the world each search came from (bug report #1023: the launcher's ETA was everyone's median, which is
-- North America's: 10 seconds, shown to a player in Sydney who waits 5 minutes). mm places the ticket's address
-- (GeoIP) and writes only the area (`mm::geo::Loc::area`: 'na', 'sa', 'eu', 'africa', 'asia' or 'oceania'), never the
-- place. '' is not known: no GeoIP database, an address it does not place, and every row before this.

ALTER TABLE queue_searches ADD COLUMN area text NOT NULL DEFAULT '';
