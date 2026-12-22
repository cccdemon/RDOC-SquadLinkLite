-- Singularity part 2 "Funk": per-channel end-to-end flag, Speak for members,
-- and the right to switch a channel into encrypted mode for owners.
ALTER TABLE channels ADD COLUMN e2e INTEGER NOT NULL DEFAULT 0;
UPDATE roles SET perms = perms | 4 WHERE id = 'member';
UPDATE roles SET perms = perms | 32768 WHERE id = 'owner';
