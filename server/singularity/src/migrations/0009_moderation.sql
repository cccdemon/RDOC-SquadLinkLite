-- Moderation: roles have a rank (who stands above whom), two more built-in
-- roles, bans by key and a moderation log.
ALTER TABLE roles ADD COLUMN rank INTEGER NOT NULL DEFAULT 0;
-- perm::ALL with MOVE_MEMBERS and VIEW_AUDIT; rank RANK_OWNER.
UPDATE roles SET perms = 1048575, rank = 1000 WHERE id = 'owner';
-- RANK_ADMIN, RANK_MODERATOR, perm::MODERATOR_DEFAULT.
INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('admin', 'Admin', 1048575, 1, 900);
INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('moderator', 'Moderator', 926623, 1, 500);

CREATE TABLE bans (
    id       TEXT PRIMARY KEY,
    -- The banned key. The name is what the member was called.
    sign_pub BLOB NOT NULL UNIQUE,
    kem_pub  BLOB NOT NULL,
    name     TEXT NOT NULL,
    by_name  TEXT NOT NULL,
    at       INTEGER NOT NULL,
    reason   TEXT NOT NULL
);

CREATE TABLE audit (
    n          INTEGER PRIMARY KEY AUTOINCREMENT,
    at         INTEGER NOT NULL,
    actor_name TEXT NOT NULL,
    action     TEXT NOT NULL,
    target     TEXT NOT NULL,
    detail     TEXT NOT NULL
);
