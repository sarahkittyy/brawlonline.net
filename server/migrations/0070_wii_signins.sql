-- Wiis waiting to be signed in with a code (docs/wii.md, "Signing in"; common::wii_signin). accounts makes one for the
-- app, mm for the game's own sign-in screen, and accounts approves both on brawlonline.net/wii/signin. A row lives at
-- most 10 minutes.
CREATE TABLE wii_signins (
    -- SHA-256 of the secret only that Wii (or mm, for a game) knows: reading this table signs nobody in.
    secret_hash bytea       PRIMARY KEY,
    code        text        NOT NULL UNIQUE,
    expires_at  timestamptz NOT NULL,
    -- Who approved it, and when their profile was first handed out.
    uid         uuid        NULL REFERENCES users (uid) ON DELETE CASCADE,
    delivered_at timestamptz NULL
);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        GRANT SELECT, INSERT, UPDATE, DELETE ON wii_signins TO pp_mm;
    END IF;
END
$$;
