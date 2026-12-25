-- Protocol 13: reactions to messages, the mentions a member has not read
-- yet, and the right to mention roles and everyone.
--
-- A reaction is a change of a message and is written as an event next to
-- the current state, like an edit: message_events.kind gains 'react' and
-- 'unreact' (the emoji stands in its text column). That column has no
-- CHECK, the comment in 0004 only names the kinds of its time, so the
-- table itself needs no change.

-- What the server honoured of the role and everyone mentions in the text
-- (JSON of `BroadMentions`); NULL for none and after a deletion.
ALTER TABLE messages ADD COLUMN mentions TEXT;

CREATE TABLE reactions (
    origin     TEXT NOT NULL,
    message_id TEXT NOT NULL,
    emoji      TEXT NOT NULL,
    -- No reference to users: a member that left keeps its reactions, as
    -- messages.author does.
    user_id    TEXT NOT NULL,
    at         INTEGER NOT NULL,
    PRIMARY KEY (origin, message_id, emoji, user_id),
    FOREIGN KEY (origin, message_id) REFERENCES messages(origin, id) ON DELETE CASCADE
);

-- One row per member and message that mentions it and that it has not
-- read. broad: 0 it was named itself, 1 through a role or "everyone".
CREATE TABLE mentions (
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    origin     TEXT NOT NULL,
    message_id TEXT NOT NULL,
    seq        INTEGER NOT NULL,
    broad      INTEGER NOT NULL CHECK (broad IN (0, 1)),
    PRIMARY KEY (user_id, origin, message_id),
    FOREIGN KEY (origin, message_id) REFERENCES messages(origin, id) ON DELETE CASCADE
);
CREATE INDEX mentions_user_channel ON mentions(user_id, channel_id, seq);

-- perm::MENTION_ROLES (bit 20). Every built-in role holds it, the member
-- too: every member may mention roles and everyone until an admin takes
-- the right away. Roles an operator made are left as they are.
UPDATE roles SET perms = perms | 1048576 WHERE id IN ('owner', 'admin', 'moderator', 'member');
