-- The launchers' global chat (docs/design/global-chat.md, Sarah's board 2026-12-02): every line
-- sent, kept a week (Sarah: "we should not store endless chat history, but we should store
-- maybe the last week") so an admin can see what was deleted or filtered and by whom. The social hub
-- holds the last lines in memory and reads them back from here at a restart.
CREATE TABLE global_chat_lines (
    id         bigserial   PRIMARY KEY,
    uid        uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    text       text        NOT NULL CHECK (text <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    -- Sent while the author was muted: only their own launcher saw it.
    muted      boolean     NOT NULL DEFAULT false,
    -- The name filter flagged it (before it went out, or later: then it was deleted too).
    flagged    boolean     NOT NULL DEFAULT false,
    -- Removed for everyone: by an admin (deleted_by `launcher:<uid>`) or the filter (`slur-filter`).
    deleted_at timestamptz,
    deleted_by text
);

CREATE INDEX global_chat_lines_created ON global_chat_lines (created_at);

-- The name filter's samples may be chat lines too (`pp-admin filter sample add chat ...`).
ALTER TABLE name_filter_samples DROP CONSTRAINT name_filter_samples_what_check;
ALTER TABLE name_filter_samples
    ADD CONSTRAINT name_filter_samples_what_check CHECK (what IN ('name', 'code', 'room', 'social', 'chat'));
