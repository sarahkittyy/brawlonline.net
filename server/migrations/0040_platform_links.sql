-- A Brawl Online account's link to its account on a tournament platform
-- (docs/design/tournaments.md section 6.5): start.gg by OAuth; parry.gg later.

CREATE TABLE platform_links (
    uid              uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    platform         text        NOT NULL CHECK (platform IN ('startgg')),
    -- The platform's own id of the user: one of theirs is one of ours.
    platform_user_id text        NOT NULL,
    -- What the platform calls them (start.gg: the gamer tag, and the user's slug).
    name             text        NOT NULL DEFAULT '',
    slug             text        NOT NULL DEFAULT '',
    -- What was granted, space separated.
    scopes           text        NOT NULL DEFAULT '',
    -- Encrypted with a key that is only in accounts' environment (links.rs).
    access_token     text        NOT NULL,
    refresh_token    text        NOT NULL DEFAULT '',
    expires_at       timestamptz NOT NULL,
    linked_at        timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (uid, platform),
    UNIQUE (platform, platform_user_id)
);

-- A link being made: the launcher asked for it, the browser has not come back yet. `ticket` is
-- the SHA-256 of what the browser carries; rows older than ten minutes are dead.
CREATE TABLE platform_link_tickets (
    ticket     text        PRIMARY KEY,
    uid        uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    platform   text        NOT NULL,
    scopes     text        NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX platform_link_tickets_uid ON platform_link_tickets (uid);
