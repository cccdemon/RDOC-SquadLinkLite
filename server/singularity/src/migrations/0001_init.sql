CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE users (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    sign_pub   BLOB NOT NULL,
    kem_pub    BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL,
    left_at    INTEGER
);

CREATE TABLE roles (
    id      TEXT PRIMARY KEY,
    name    TEXT NOT NULL,
    perms   INTEGER NOT NULL,
    builtin INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE user_roles (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role_id TEXT NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, role_id)
);

CREATE TABLE categories (
    id       TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    position INTEGER NOT NULL
);

CREATE TABLE channels (
    id          TEXT PRIMARY KEY,
    category_id TEXT REFERENCES categories(id) ON DELETE SET NULL,
    kind        TEXT NOT NULL,
    name        TEXT NOT NULL,
    position    INTEGER NOT NULL
);

CREATE TABLE channel_overrides (
    channel_id  TEXT REFERENCES channels(id) ON DELETE CASCADE,
    category_id TEXT REFERENCES categories(id) ON DELETE CASCADE,
    role_id     TEXT NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    allow       INTEGER NOT NULL,
    deny        INTEGER NOT NULL,
    CHECK ((channel_id IS NULL) != (category_id IS NULL))
);
CREATE UNIQUE INDEX channel_overrides_channel ON channel_overrides(channel_id, role_id) WHERE channel_id IS NOT NULL;
CREATE UNIQUE INDEX channel_overrides_category ON channel_overrides(category_id, role_id) WHERE category_id IS NOT NULL;

CREATE TABLE invites (
    id         TEXT PRIMARY KEY,
    code_hash  TEXT NOT NULL UNIQUE,
    created_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER,
    max_uses   INTEGER,
    uses       INTEGER NOT NULL DEFAULT 0,
    revoked    INTEGER NOT NULL DEFAULT 0
);

INSERT INTO roles (id, name, perms, builtin) VALUES ('owner', 'Besitzer', 32767, 1);
INSERT INTO roles (id, name, perms, builtin) VALUES ('member', 'Mitglied', 3, 1);
