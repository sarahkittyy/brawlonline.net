-- The last thing somebody else (or the start) did to a player in an event, and why, so that they
-- are told the next time their launcher is open, not only when it was open at the moment
-- (docs/design/tournaments.md section 16). One per player and event, the newest; gone once they
-- enter again or leave by themselves.
CREATE TABLE tournament_notes (
    code     text        NOT NULL,
    event    smallint    NOT NULL,
    uid      uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    -- entered, removed, reinstated: by staff. teamed: `from_uid` is their partner now.
    -- partner-left: `from_uid` was, and they are entered alone. Taken out by the start:
    -- missed-check-in (they did not check in), partner-missed-check-in (`from_uid` did not),
    -- no-partner (a doubles player who had none).
    what     text        NOT NULL CHECK (what IN ('entered', 'removed', 'reinstated', 'teamed', 'partner-left',
                                                  'missed-check-in', 'partner-missed-check-in', 'no-partner')),
    from_uid uuid        NULL REFERENCES users (uid) ON DELETE CASCADE,
    at       timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (code, event, uid),
    FOREIGN KEY (code, event) REFERENCES tournament_events (code, event) ON DELETE CASCADE
);
CREATE INDEX tournament_notes_uid ON tournament_notes (uid);
