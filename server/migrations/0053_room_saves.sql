-- The saves Other Games lobbies start from (docs/design/room-lobby.md, decision 5; Sarah's board,
-- 2026-12-04, bug report #461: "let's just go back to sending the host's save on room start, with
-- no warning", without collect.vff). A host's launcher puts its Brawl save here when it hosts,
-- packed (room_save.ts: the files' names and sizes, then their bytes deflated; collect.vff, the
-- Stage Builder stages, replays and snapshots, left out), under the SHA-256 of the pack, which the
-- server checks. Every starter's launcher fetches it by the room's `build.save` before Dolphin
-- starts, so every machine boots from the same files. Deleted when unused for a day; its rows are
-- not backed up (pp-backup.sh).
CREATE TABLE room_saves (
    key          text        PRIMARY KEY CHECK (key ~ '^[0-9a-f]{64}$'),
    pack         bytea       NOT NULL,
    bytes        bigint      NOT NULL CHECK (bytes > 0),
    uploaded_by  uuid        NULL REFERENCES users (uid) ON DELETE SET NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    used_at      timestamptz NOT NULL DEFAULT now()
);
