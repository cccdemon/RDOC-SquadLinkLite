-- Singularity part 4a "Text": messages of text channels and of the chat of
-- voice channels. A message is named by (origin server, id) for good;
-- edits and deletions are kept as events next to the current state
-- (preparation for federation). Members may write and attach from now on,
-- owners may delete other members' messages.
CREATE TABLE messages (
    origin     TEXT NOT NULL,
    id         TEXT NOT NULL,
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    -- No reference to users: a member that left keeps its messages.
    author     TEXT NOT NULL,
    at         INTEGER NOT NULL,
    edited_at  INTEGER,
    -- NULL: deleted.
    text       TEXT,
    nonce      TEXT NOT NULL,
    PRIMARY KEY (origin, id)
);
CREATE UNIQUE INDEX messages_channel_seq ON messages(channel_id, seq);
CREATE UNIQUE INDEX messages_author_nonce ON messages(author, nonce);

CREATE TABLE message_events (
    n          INTEGER PRIMARY KEY AUTOINCREMENT,
    origin     TEXT NOT NULL,
    message_id TEXT NOT NULL,
    -- 'edit' or 'delete'
    kind       TEXT NOT NULL,
    at         INTEGER NOT NULL,
    by         TEXT NOT NULL,
    -- The text an edit set; NULL for a deletion and after one.
    text       TEXT,
    FOREIGN KEY (origin, message_id) REFERENCES messages(origin, id) ON DELETE CASCADE
);
CREATE INDEX message_events_message ON message_events(origin, message_id);

UPDATE roles SET perms = perms | 24 WHERE id = 'member';
UPDATE roles SET perms = perms | 131072 WHERE id = 'owner';
