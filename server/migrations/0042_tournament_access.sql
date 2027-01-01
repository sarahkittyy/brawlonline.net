-- Who sees tournaments and who creates them (docs/design/tournaments.md 12.1), switched with
-- `pp-admin tournament` while accounts runs (read on each request): one row of switches, and the
-- testers who see tournaments while they are hidden from everyone else. As on the first push to
-- prod: hidden but to testers (none yet) and admin accounts, and only admin accounts create them.
CREATE TABLE tournament_access (
    one           boolean     PRIMARY KEY DEFAULT true CHECK (one),
    testers_only  boolean     NOT NULL DEFAULT true,
    admins_create boolean     NOT NULL DEFAULT true,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    updated_by    text        NOT NULL DEFAULT 'migration'
);
INSERT INTO tournament_access DEFAULT VALUES;

CREATE TABLE tournament_testers (
    uid      uuid        PRIMARY KEY REFERENCES users (uid) ON DELETE CASCADE,
    added_at timestamptz NOT NULL DEFAULT now(),
    added_by text        NOT NULL
);
