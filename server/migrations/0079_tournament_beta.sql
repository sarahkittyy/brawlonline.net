-- The tournaments' closed beta (docs/design/tournaments.md 12.1): organizers ("TOs") beside the
-- testers of 0042, and who is in it in one place; and what the start.gg link needs to never lose
-- an account (links.rs).

-- They create tournaments while only admin accounts do otherwise, and see them as testers do.
CREATE TABLE tournament_organizers (
    uid      uuid        PRIMARY KEY REFERENCES users (uid) ON DELETE CASCADE,
    added_at timestamptz NOT NULL DEFAULT now(),
    added_by text        NOT NULL
);

-- Whether tournaments are there for an account: everyone's once they are public, until then an
-- admin account's, a tester's and an organizer's.
CREATE FUNCTION tournament_seen_by(who uuid) RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT NOT COALESCE((SELECT testers_only FROM tournament_access), true)
        OR EXISTS (SELECT 1 FROM tournament_testers t WHERE t.uid = who)
        OR EXISTS (SELECT 1 FROM tournament_organizers o WHERE o.uid = who)
        OR EXISTS (SELECT 1 FROM users u WHERE u.uid = who AND u.role = 'admin')
$$;

-- start.gg would not renew a link's sign-in: the link stays, and is tried again after this.
ALTER TABLE platform_links ADD COLUMN renew_after timestamptz NULL;

-- A link waits for the Approve of the browser that came back from start.gg, which alone has the
-- key this is the SHA-256 of. (Rows of before are dead within ten minutes.)
DELETE FROM platform_link_pending;
ALTER TABLE platform_link_pending ADD COLUMN browser text NOT NULL;
CREATE INDEX platform_link_pending_browser ON platform_link_pending (browser);
-- Every link asks there now, the launcher's too.
ALTER TABLE platform_link_tickets DROP COLUMN web;
-- A player's start.gg sign-in was only ever to say who they are: none is kept.
UPDATE platform_links SET access_token = '', refresh_token = ''
 WHERE platform = 'startgg' AND scopes NOT LIKE '%tournament.manager%';
