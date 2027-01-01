-- Linked events (docs/design/tournaments.md sections 6, 7 and 20): an event here that is played
-- from an event on start.gg or parry.gg. Its entrants, seeds and bracket are the platform's; its
-- sets are played here, and what happens to them is written back there.

-- What the event follows on the platform, and what the last read of it found (accounts'
-- tournaments::follow::Link): the platform's event, its bracket, its entrants by seed, the
-- platform's id of each set of the run here, and the link's health. NULL: an event of ours alone.
ALTER TABLE tournament_events ADD COLUMN platform jsonb NULL;

-- An entry of a linked event is one of the platform's entrants: its id there and its name there
-- (an entrant nobody here is matched to yet has no members).
ALTER TABLE tournament_entries
    ADD COLUMN platform_entrant text NULL,
    ADD COLUMN platform_name    text NOT NULL DEFAULT '';
CREATE UNIQUE INDEX tournament_entries_platform ON tournament_entries (code, event, platform_entrant)
    WHERE platform_entrant IS NOT NULL;

-- What is to be written to the platform, in order, per event: a set called, a player there, a
-- game started, the games so far, a result, a result taken back. queued: not written yet (the
-- platform did not answer, or it waits for the ones before it). done: written. failed: the
-- platform refused it (a set it has another result for); what it refused is shown to the staff.
CREATE TABLE tournament_platform_writes (
    id         bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    code       text        NOT NULL,
    event      smallint    NOT NULL,
    set_id     integer     NULL,
    op         jsonb       NOT NULL,
    state      text        NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'done', 'failed')),
    tries      integer     NOT NULL DEFAULT 0,
    error      text        NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    tried_at   timestamptz NULL,
    done_at    timestamptz NULL,
    FOREIGN KEY (code, event) REFERENCES tournament_events (code, event) ON DELETE CASCADE
);
CREATE INDEX tournament_platform_writes_queued ON tournament_platform_writes (code, event, id)
    WHERE state = 'queued';
CREATE INDEX tournament_platform_writes_event ON tournament_platform_writes (code, event, id DESC);
