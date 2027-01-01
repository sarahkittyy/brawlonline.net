-- When somebody gave a member of a tournament's staff the role they have, so that they are told the
-- next time their launcher is open (docs/design/tournaments.md section 16). Null for who made it.
ALTER TABLE tournament_staff ADD COLUMN role_at timestamptz NULL;
