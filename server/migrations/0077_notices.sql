-- Notifications an admin sends to every launcher (docs/social-protocol.md §11): written by `pp-admin notify` or the
-- launcher's Admin window, shown until the player closes them. (0071-0076 are the tournaments branch's.)
CREATE TABLE notices (
    id           bigserial   PRIMARY KEY,
    text         text        NOT NULL CHECK (btrim(text) <> ''),
    -- Launchers open when it is sent play the invite sound.
    sound        boolean     NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    -- Launchers that open before this get it too.
    show_until   timestamptz NOT NULL,
    -- The audit actor: `admin-cli:<user>`, `launcher:<uid>`.
    sent_by      text        NOT NULL,
    -- Taken back: gone from every launcher.
    withdrawn_at timestamptz NULL
);
