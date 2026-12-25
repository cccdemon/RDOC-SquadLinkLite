-- Who sees a category or a channel. 'everyone', or 'only' with the roles
-- and members listed in access_roles / access_users; a channel may also
-- say 'inherit': whatever its category says. There are allow lists only.
ALTER TABLE categories ADD COLUMN access TEXT NOT NULL DEFAULT 'everyone' CHECK (access IN ('everyone', 'only'));
ALTER TABLE channels ADD COLUMN access TEXT NOT NULL DEFAULT 'inherit' CHECK (access IN ('everyone', 'inherit', 'only'));

CREATE TABLE access_roles (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('category', 'channel')),
    target_id   TEXT NOT NULL,
    role_id     TEXT NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    PRIMARY KEY (target_kind, target_id, role_id)
);

CREATE TABLE access_users (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('category', 'channel')),
    target_id   TEXT NOT NULL,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (target_kind, target_id, user_id)
);

-- The lists go with what they belong to.
CREATE TRIGGER access_category_deleted AFTER DELETE ON categories BEGIN
    DELETE FROM access_roles WHERE target_kind = 'category' AND target_id = OLD.id;
    DELETE FROM access_users WHERE target_kind = 'category' AND target_id = OLD.id;
END;
CREATE TRIGGER access_channel_deleted AFTER DELETE ON channels BEGIN
    DELETE FROM access_roles WHERE target_kind = 'channel' AND target_id = OLD.id;
    DELETE FROM access_users WHERE target_kind = 'channel' AND target_id = OLD.id;
END;

-- Planned in part 1 for rights per channel, never read or written.
DROP TABLE channel_overrides;
