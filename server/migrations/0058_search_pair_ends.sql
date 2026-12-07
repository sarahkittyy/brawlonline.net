-- A launcher search's pair ends early (docs/design/games-review.md §11, card 1296): the player cancelled
-- (`DELETE /v1/me/search`), or their launcher could not hand the game off ("close Project+ first"). mm, which
-- holds the two for each other for a while, reads `ended_at` and lets both search with anyone at once.
-- accounts deletes rows older than a day.

ALTER TABLE search_pairs ADD COLUMN ended_at TIMESTAMPTZ;
