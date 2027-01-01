-- A notification for one player (docs/social-protocol.md §11): only their launcher gets it. NULL: every launcher.
ALTER TABLE notices ADD COLUMN to_uid uuid NULL REFERENCES users (uid) ON DELETE CASCADE;
