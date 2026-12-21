-- Discord accounts connected through Discord's own sign-in (OAuth2, scope `identify`;
-- docs/design/coins-backend.md). The Discord bot finds the Brawl Online account behind a Discord user
-- with it. A Discord username typed into the profile (profiles.discord) is a different thing and stays
-- as it is. One Discord account belongs to one Brawl Online account: connecting it from another
-- account moves it there.
--
-- 0067: main ends at 0065 and the skins branch holds 0066.
CREATE TABLE discord_links (
    uid         uuid        PRIMARY KEY REFERENCES users (uid) ON DELETE CASCADE,
    -- Discord's user id (a snowflake, as text, as Discord sends it): the username can change, the id not.
    discord_id  text        NOT NULL UNIQUE,
    -- The username, the display name (global_name, often unset) and the avatar hash, as of the last
    -- connect.
    username    text        NOT NULL,
    global_name text        NULL,
    avatar      text        NULL,
    linked_at   timestamptz NOT NULL DEFAULT now()
);
