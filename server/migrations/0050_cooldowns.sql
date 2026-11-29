-- Cooldowns: a time an account may not search a mode (only Ranked so far), from the server's own
-- rules or from `pp-admin cooldown add` (Sarah's board, card 1012, 2026-11-29: "a generic cooldown
-- manager, like sudo pp-admin cooldown (list,add,remove)").
--
-- The first rule that writes one: a Ranked set is cancelled at its third desync (the leave
-- 'desync', both games report it) and void, nobody rated. A player whose Ranked sets were
-- cancelled so against two different opponents in 24 h gets a 12 h Ranked cooldown, reason
-- 'desync', and their launcher a popup asking for a bug report until they send one or close it
-- (`notice_pending`). The match quality's own cooldown (0027: 3 faults in 24 h) is still worked out
-- from mm_matches.fault; mm reads both at a Ranked search (common::db's account query).

ALTER TABLE leave_reports DROP CONSTRAINT leave_reports_kind_check;
ALTER TABLE leave_reports ADD CONSTRAINT leave_reports_kind_check
    CHECK (kind IN ('left', 'opponent_left', 'match_quality', 'ping_declined', 'desync'));

CREATE TABLE cooldowns (
    id             bigserial   PRIMARY KEY,
    uid            uuid        NOT NULL REFERENCES users(uid) ON DELETE CASCADE,
    -- What it keeps the account out of.
    scope          text        NOT NULL DEFAULT 'ranked' CHECK (scope IN ('ranked')),
    -- 'desync' (the server's rule above) or 'admin'.
    reason         text        NOT NULL,
    note           text        NOT NULL DEFAULT '',
    starts_at      timestamptz NOT NULL DEFAULT now(),
    ends_at        timestamptz NOT NULL,
    -- 'server', or the admin CLI's actor.
    created_by     text        NOT NULL,
    -- The launcher shows the reason's popup until the player sends a bug report or closes it.
    notice_pending boolean     NOT NULL DEFAULT false
);
CREATE INDEX cooldowns_uid_idx ON cooldowns (uid, ends_at);

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        -- The cooldown in common::db's account query.
        GRANT SELECT (uid, scope, reason, ends_at) ON cooldowns TO pp_mm;
    END IF;
END
$$;
