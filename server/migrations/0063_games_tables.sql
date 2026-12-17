-- mm's games table published without a deploy (pp-admin games publish, docs/design/mod-releases.md section 11): the
-- whole file as published. mm plays the row of the highest version when it is higher than the version of the file it
-- was built with (config/games.json), and reads them every 30 s; launchers read the table mm plays (GET /v1/games).
CREATE TABLE games_tables (
    version bigint PRIMARY KEY CHECK (version > 0),
    body text NOT NULL,
    note text NOT NULL DEFAULT '',
    published_at timestamptz NOT NULL DEFAULT now()
);
