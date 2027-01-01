-- Tournaments (docs/design/tournaments.md). New tables only.
--
-- A tournament has one or more events; an event is one bracket, of single players or of teams of
-- two. Anyone creates a tournament; `featured` is an admin's (users.role = 'admin') choice and puts
-- it above the others in the list. The tournament holds what its events share (name, staff,
-- listing); an event holds what a bracket needs: `settings` is accounts' EventSettings and `run`
-- the `tournament` crate's Run (the bracket's results and the called sets) once it started, one
-- document per event, changed under the row's lock.
CREATE TABLE tournaments (
    -- Six letters as a ruleset's code: brawlonline.net/t/<code>.
    code         text        PRIMARY KEY,
    name         text        NOT NULL,
    description  text        NOT NULL DEFAULT '',
    starts_at    timestamptz NULL,
    -- draft: its staff's only. open: published; its events say where each of them is.
    state        text        NOT NULL DEFAULT 'draft' CHECK (state IN ('draft', 'open', 'cancelled')),
    -- false: reached by its link only.
    listed       boolean     NOT NULL DEFAULT true,
    featured     boolean     NOT NULL DEFAULT false,
    created_by   uuid        NULL REFERENCES users (uid) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX tournaments_listed ON tournaments (featured, created_at DESC) WHERE listed;

-- Who runs one tournament. The creator is its owner; users.role = 'admin' counts as owner of all.
-- owner: everything. admin: everything but handing it over and deleting it. mod: the brackets'
-- results and sets, not the tournament's details.
CREATE TABLE tournament_staff (
    code     text        NOT NULL REFERENCES tournaments (code) ON DELETE CASCADE,
    uid      uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    role     text        NOT NULL CHECK (role IN ('owner', 'admin', 'mod')),
    added_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (code, uid)
);
CREATE INDEX tournament_staff_uid ON tournament_staff (uid);

-- 1, 2, ... within the tournament.
CREATE TABLE tournament_events (
    code         text        NOT NULL REFERENCES tournaments (code) ON DELETE CASCADE,
    event        smallint    NOT NULL,
    name         text        NOT NULL,
    state        text        NOT NULL DEFAULT 'registration'
                 CHECK (state IN ('registration', 'check-in', 'running', 'complete')),
    settings     jsonb       NOT NULL,
    run          jsonb       NULL,
    started_at   timestamptz NULL,
    completed_at timestamptz NULL,
    PRIMARY KEY (code, event)
);

-- One side of an event's bracket: a player, or a team (in a doubles event a player is entered
-- alone first: an entry with one member until a partner joins it). `seed`: before the start,
-- staff's order (NULL: by rating); from the start on, the entry's seed in the bracket, 1 to the
-- entry count. `place` once it has played its last set.
CREATE TABLE tournament_entries (
    id            bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    code          text        NOT NULL,
    event         smallint    NOT NULL,
    entered_at    timestamptz NOT NULL DEFAULT now(),
    seed          integer     NULL,
    place         integer     NULL,
    FOREIGN KEY (code, event) REFERENCES tournament_events (code, event) ON DELETE CASCADE
);
CREATE INDEX tournament_entries_event ON tournament_entries (code, event);

-- Who an entry is. A player is in one entry of an event (code and event are the entry's, repeated
-- for that), and checks in for themselves.
CREATE TABLE tournament_entry_members (
    entry         bigint      NOT NULL REFERENCES tournament_entries (id) ON DELETE CASCADE,
    code          text        NOT NULL,
    event         smallint    NOT NULL,
    uid           uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    joined_at     timestamptz NOT NULL DEFAULT now(),
    checked_in_at timestamptz NULL,
    PRIMARY KEY (entry, uid),
    UNIQUE (code, event, uid)
);
CREATE INDEX tournament_entry_members_uid ON tournament_entry_members (uid);

-- A doubles player asking another to be their partner. Several can ask the same player; the one
-- who is asked accepts by asking back. All of a pair's requests go when they are a team.
CREATE TABLE tournament_partner_requests (
    code       text        NOT NULL,
    event      smallint    NOT NULL,
    from_uid   uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    to_uid     uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (code, event, from_uid, to_uid),
    FOREIGN KEY (code, event) REFERENCES tournament_events (code, event) ON DELETE CASCADE,
    CHECK (from_uid <> to_uid)
);
CREATE INDEX tournament_partner_requests_to ON tournament_partner_requests (to_uid);

-- Chat (docs/design/tournaments.md section 17): the tournament's room and each player's thread
-- with its staff, relayed and stored by accounts, kept a year.
CREATE TABLE tournament_messages (
    id         bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    code       text        NOT NULL REFERENCES tournaments (code) ON DELETE CASCADE,
    -- NULL: the tournament's room. Else the player whose thread with the staff it is.
    thread     uuid        NULL REFERENCES users (uid) ON DELETE CASCADE,
    from_uid   uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    body       text        NOT NULL,
    -- The set a line of a thread is about, when it names one.
    event      smallint    NULL,
    set_id     integer     NULL,
    -- A line of the room staff pinned to its top.
    pinned     boolean     NOT NULL DEFAULT false,
    -- A muted (shadowbanned) author's line: kept for them alone.
    muted      boolean     NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX tournament_messages_thread ON tournament_messages (code, thread, id);
CREATE INDEX tournament_messages_age ON tournament_messages (created_at);
