-- Singularity part 4c "Linkvorschau": what the server read from the pages a
-- message links to. A preview's picture is a row in `files` with the state
-- 'preview', so it is stored, served and removed like any other file.
CREATE TABLE previews (
    message_origin TEXT NOT NULL,
    message_id     TEXT NOT NULL,
    position       INTEGER NOT NULL,
    url            TEXT NOT NULL,
    site           TEXT,
    title          TEXT,
    description    TEXT,
    image_file     TEXT,
    PRIMARY KEY (message_origin, message_id, position),
    FOREIGN KEY (message_origin, message_id) REFERENCES messages(origin, id) ON DELETE CASCADE
);
