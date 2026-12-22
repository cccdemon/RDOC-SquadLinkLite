-- Singularity part 3 "Flüstern": who blocks whose direct whisper, and the
-- right to appoint channel commanders for owners.
CREATE TABLE whisper_blocks (
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blocked_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, blocked_id)
);
UPDATE roles SET perms = perms | 65536 WHERE id = 'owner';
