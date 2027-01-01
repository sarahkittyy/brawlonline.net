-- A chat for every set (docs/design/tournaments.md section 17): a line of tournament_messages with
-- no thread and a set is in that set's chat (its players and the tournament's staff); one with
-- neither is in the tournament's room, as before.
CREATE INDEX tournament_messages_set ON tournament_messages (code, event, set_id, id)
    WHERE thread IS NULL AND set_id IS NOT NULL;

-- The last line each account read of each of a tournament's chats, so what is not read is the same
-- on every computer they use, and outside the tournament's page.
CREATE TABLE tournament_chat_reads (
    uid     uuid   NOT NULL REFERENCES users (uid) ON DELETE CASCADE,
    code    text   NOT NULL REFERENCES tournaments (code) ON DELETE CASCADE,
    -- 'room'; '@<uid>', a player's thread with the staff; '<event>/<set>', a set's.
    chat    text   NOT NULL,
    last_id bigint NOT NULL,
    PRIMARY KEY (uid, code, chat)
);
