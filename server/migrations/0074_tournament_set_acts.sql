-- What a tournament's staff did to its sets, and who (docs/design/tournaments.md section 16): so a
-- second TO who acts on what the first already changed is told who changed it, and so an act on a
-- set its own player's hand made shows as one to the rest of the staff.
CREATE TABLE tournament_set_acts (
    id     bigserial   PRIMARY KEY,
    code   text        NOT NULL,
    event  smallint    NOT NULL,
    set_id integer     NOT NULL,
    uid    uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    -- The act's name in the API (`forfeit`, `score`, ...).
    what   text        NOT NULL,
    -- They play in that set.
    own    boolean     NOT NULL,
    at     timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (code, event) REFERENCES tournament_events (code, event) ON DELETE CASCADE
);
CREATE INDEX tournament_set_acts_set ON tournament_set_acts (code, event, set_id, id);
