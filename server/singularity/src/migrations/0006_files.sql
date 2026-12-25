-- Singularity part 4b "Dateien": files attached to messages. The bytes live
-- on disk under <data dir>/files/<id> (sealed with a key derived from
-- DATA_KEY); this table says what they are and which message carries them.
-- A file is 'pending' once announced, 'ready' once its bytes are stored,
-- 'attached' once a message names it. What is not attached is removed
-- after a few minutes.
CREATE TABLE files (
    id             TEXT PRIMARY KEY,
    channel_id     TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    uploader       TEXT NOT NULL,
    name           TEXT NOT NULL,
    size           INTEGER NOT NULL,
    -- 'image/png' etc. when the content was recognised as such; else NULL.
    image          TEXT,
    created_at     INTEGER NOT NULL,
    state          TEXT NOT NULL,
    message_origin TEXT,
    message_id     TEXT,
    position       INTEGER
);
CREATE INDEX files_message ON files(message_origin, message_id);
CREATE INDEX files_state ON files(state, created_at);
