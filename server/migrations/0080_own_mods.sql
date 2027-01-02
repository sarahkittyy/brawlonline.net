-- Mods on our own server (docs/design/own-mods.md): an admin uploads them (the launcher's Admin box, `pp-admin mods`), and
-- every launcher lists them on its Skins page beside GameBanana's. Their files are in accounts' MODS_DIR.
CREATE TABLE own_mods (
    id          bigserial   PRIMARY KEY,
    -- The fighter it is for (gmCharacterKind, as the launcher's lists have it).
    fighter     smallint    NOT NULL CHECK (fighter BETWEEN 0 AND 255),
    name        text        NOT NULL CHECK (btrim(name) <> ''),
    author      text        NOT NULL DEFAULT '',
    -- The author's own page (https), or ''.
    author_page text        NOT NULL DEFAULT '',
    description text        NOT NULL DEFAULT '',
    -- One a line.
    credits     text        NOT NULL DEFAULT '',
    nsfw        boolean     NOT NULL DEFAULT false,
    -- Only admins see it.
    hidden      boolean     NOT NULL DEFAULT false,
    -- An admin took the Verified mark away, whatever the check found.
    unverified  boolean     NOT NULL DEFAULT false,
    -- What the launcher's check found in the file: its costumes, those that play online, and offline only.
    costumes    integer     NOT NULL DEFAULT 0,
    online      integer     NOT NULL DEFAULT 0,
    offline     integer     NOT NULL DEFAULT 0,
    -- The file's stored name in MODS_DIR, the name it was uploaded under, and its size.
    file        text        NOT NULL,
    file_name   text        NOT NULL,
    file_bytes  bigint      NOT NULL,
    -- Its pictures' stored names, the first one first.
    pictures    text[]      NOT NULL DEFAULT '{}',
    downloads   bigint      NOT NULL DEFAULT 0,
    added_at    timestamptz NOT NULL DEFAULT now(),
    -- Its file was last replaced.
    refreshed_at timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    -- The audit actor: `admin-cli:<user>`, `launcher:<uid>`.
    added_by    text        NOT NULL
);

-- Every file in MODS_DIR. One that no mod uses for a day is deleted (own_mods.rs `sweep`).
CREATE TABLE own_mod_files (
    name        text        PRIMARY KEY,
    bytes       bigint      NOT NULL,
    uploaded_at timestamptz NOT NULL DEFAULT now()
);
