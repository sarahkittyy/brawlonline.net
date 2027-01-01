-- Connections (docs/design/tournaments.md section 21): an account's link to parry.gg beside its
-- link to start.gg, the requests that make one, and a tournament's platform with the people who
-- signed up for it there.

-- parry.gg has no login to offer: a link there is the account's own Yes to a request, and has no
-- tokens (access_token '', expires_at 'infinity').
ALTER TABLE platform_links DROP CONSTRAINT platform_links_platform_check;
ALTER TABLE platform_links ADD CONSTRAINT platform_links_platform_check CHECK (platform IN ('startgg', 'parry'));

-- The website's connect page (brawlonline.net/link/): start.gg sent the browser back, and the
-- account has not approved the link yet. Tokens encrypted as in platform_links. Ten minutes.
ALTER TABLE platform_link_tickets ADD COLUMN web boolean NOT NULL DEFAULT false;
CREATE TABLE platform_link_pending (
    uid              uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    platform         text        NOT NULL,
    platform_user_id text        NOT NULL,
    name             text        NOT NULL DEFAULT '',
    slug             text        NOT NULL DEFAULT '',
    scopes           text        NOT NULL DEFAULT '',
    access_token     text        NOT NULL,
    refresh_token    text        NOT NULL DEFAULT '',
    expires_at       timestamptz NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (uid, platform)
);

-- A platform's user says they are this account (parry.gg: they typed its connect code when they
-- signed up for a tournament). open: the account is asked. declined: it said no, and that user
-- is not asked about again until the account resets its declined requests.
CREATE TABLE platform_link_requests (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    uid              uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    platform         text        NOT NULL CHECK (platform IN ('parry')),
    platform_user_id text        NOT NULL,
    name             text        NOT NULL DEFAULT '',
    -- The tournament whose sign-up it came from.
    code             text        NULL REFERENCES tournaments (code) ON DELETE SET NULL,
    state            text        NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'declined')),
    created_at       timestamptz NOT NULL DEFAULT now(),
    answered_at      timestamptz NULL,
    UNIQUE (uid, platform, platform_user_id)
);
CREATE INDEX platform_link_requests_user ON platform_link_requests (platform, platform_user_id);

-- A tournament that is played from a start.gg or a parry.gg tournament (never both).
-- platform_ref: its name in its address there (parry.gg/<ref>, start.gg/tournament/<ref>).
-- platform_state: what the last read found, for the staff's alerts.
ALTER TABLE tournaments
    ADD COLUMN platform       text        NULL CHECK (platform IN ('startgg', 'parry')),
    ADD COLUMN platform_ref   text        NOT NULL DEFAULT '',
    ADD COLUMN platform_id    text        NOT NULL DEFAULT '',
    ADD COLUMN platform_state jsonb       NOT NULL DEFAULT '{}',
    ADD COLUMN platform_read  timestamptz NULL;

-- Who signed up for it there. One row a user of the platform; someone a TO added by name there is
-- nobody's account (anonymous).
CREATE TABLE tournament_platform_entrants (
    code             text        NOT NULL REFERENCES tournaments (code) ON DELETE CASCADE,
    platform_user_id text        NOT NULL,
    name             text        NOT NULL DEFAULT '',
    anonymous        boolean     NOT NULL DEFAULT false,
    -- parry.gg: what they typed for their connect code at sign-up.
    typed            text        NOT NULL DEFAULT '',
    -- A TO said which account this is, for this tournament only; it goes before any link.
    matched_uid      uuid        NULL REFERENCES users (uid) ON DELETE SET NULL,
    first_seen       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (code, platform_user_id)
);
