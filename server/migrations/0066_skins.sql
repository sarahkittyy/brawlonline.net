-- Skins online (card 2202, docs/design/skins-sync.md): the costume files players share, so the other
-- players of a match fetch and load them. accounts stores a file once per SHA-256, after
-- skin_check's checks (PUT /v1/skins/<sha256>); each account names at most 5 of them as its shared
-- skins (PUT /v1/me/skins); mm passes a match's players their opponents' shared skins of the
-- match's build (common::db's account lookup), so a lock-in can only name a file the server holds.
-- `pp-admin skins remove` takes a file down for every later match. The files and the shared lists
-- are left out of the backups (pp-backup.sh): every launcher uploads its skins and sets its list
-- again when the server lacks them.
CREATE TABLE skins (
    sha256          text        PRIMARY KEY CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    data            bytea       NOT NULL,
    size            integer     NOT NULL CHECK (size > 0),
    unpacked        integer     NOT NULL CHECK (unpacked > 0),
    -- The SHA-256 of skin_check's skeleton bytes (bone names, parents and transforms of every model).
    skeleton        text        NOT NULL,
    uploaded_by     uuid        NULL REFERENCES users (uid) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    -- 'removed': taken down (pp-admin skins remove); never served or passed again until restored.
    status          text        NOT NULL DEFAULT 'ok' CHECK (status IN ('ok', 'removed')),
    removed_at      timestamptz NULL,
    removed_reason  text        NULL
);
CREATE INDEX skins_uploaded_by ON skins (uploaded_by, created_at);

-- An account's shared skins, in its order (`position`): the file, the build it is for (mm's game
-- key, '' for Project+), its fighter (Masquerade's cosmetic id) and the stock CSS slot it stands
-- in for (`base_slot`), which every machine plays when the skin is not used.
CREATE TABLE account_skins (
    uid        uuid     NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    sha256     text     NOT NULL REFERENCES skins (sha256) ON DELETE CASCADE,
    game       text     NOT NULL DEFAULT '' CHECK (length(game) <= 64),
    fighter    smallint NOT NULL CHECK (fighter BETWEEN 0 AND 127),
    base_slot  smallint NOT NULL CHECK (base_slot BETWEEN 0 AND 49),
    position   smallint NOT NULL CHECK (position BETWEEN 0 AND 4),
    PRIMARY KEY (uid, sha256, game)
);

-- Reports of a skin (POST /v1/skins/<sha256>/report), one per account and file; `pp-admin skins
-- reports` lists them.
CREATE TABLE skin_reports (
    sha256      text        NOT NULL REFERENCES skins (sha256) ON DELETE CASCADE,
    reporter    uuid        NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    reason      text        NOT NULL CHECK (length(reason) <= 300),
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (sha256, reporter)
);

-- mm reads each player's shared skins in its account lookup (common::db MM_USER_SELECT). Without
-- these grants production's mm would fail every lookup (as 0065 fixed for ratings.rank).
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'pp_mm') THEN
        GRANT SELECT ON account_skins TO pp_mm;
        GRANT SELECT (sha256, size, status) ON skins TO pp_mm;
    END IF;
END
$$;
