-- Which catalog skins players have on (card 2202, docs/design/skins-sync.md §11): a running
-- launcher says which of its catalog skins are turned on (PUT /v1/me/skins, again every few
-- minutes), and every launcher reads the most used of the last day (GET /v1/skins/in-use) to put
-- those on the game's card and fetch them first, so that an opponent's skin is usually on the
-- machine before the match. Only counts are ever read back, never who.
CREATE TABLE skin_use (
    uid         uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    build       text        NOT NULL CHECK (length(build) BETWEEN 1 AND 64),
    catalog_id  integer     NOT NULL CHECK (catalog_id BETWEEN 1 AND 16777215),
    seen_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (uid, build, catalog_id)
);
CREATE INDEX skin_use_recent ON skin_use (build, seen_at);
