-- Tournaments held somewhere else (start.gg, parry.gg, a site of their own) that the Tournaments
-- page shows under Featured: a name, a link and a date (docs/design/tournaments.md section 12.3).
-- Written by `pp-admin tournament promo`.
CREATE TABLE tournament_promos (
    id         integer     GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name       text        NOT NULL,
    url        text        NOT NULL UNIQUE,
    starts_on  date        NOT NULL,
    -- Its last day; the same day for a tournament of one day.
    ends_on    date        NOT NULL CHECK (ends_on >= starts_on),
    added_at   timestamptz NOT NULL DEFAULT now(),
    added_by   text        NOT NULL DEFAULT ''
);
