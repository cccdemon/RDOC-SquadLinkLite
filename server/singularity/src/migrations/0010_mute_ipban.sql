-- A mute by a moderator: it stays with the member until it is lifted.
ALTER TABLE users ADD COLUMN server_muted INTEGER NOT NULL DEFAULT 0;
-- The address a ban blocks beside the key: an IPv4 address or the /64 of
-- an IPv6 address, as text. NULL: the ban names the key only.
ALTER TABLE bans ADD COLUMN addr TEXT;
