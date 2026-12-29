-- Protocol 14, part 2: the rules of a server, the waiting mark of a
-- member and the proof of its consent.

-- A pending member waits for its admission: none of its roles counts.
-- `admitted_at`: when it was admitted; NULL while it never was. Nobody
-- starts to wait by this migration.
ALTER TABLE users ADD COLUMN pending INTEGER NOT NULL DEFAULT 0 CHECK (pending IN (0, 1));
ALTER TABLE users ADD COLUMN admitted_at INTEGER;
UPDATE users SET admitted_at = created_at;

-- A required question must be answered before a member is admitted.
ALTER TABLE questions ADD COLUMN required INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1));

-- Every published version of the rules. The one in force is
-- `meta.rules_current` (absent: the server has no rules).
CREATE TABLE rule_versions (
    version INTEGER PRIMARY KEY,
    text    TEXT NOT NULL,
    at      INTEGER NOT NULL,
    by_name TEXT NOT NULL
);

-- The proof of consent: a key, its fingerprint, the version and the time,
-- nothing else. No reference to `users`: it outlives the membership and is
-- deleted one year after the key's last membership ended
-- (`store::sweep_consents`).
CREATE TABLE rule_consents (
    n           INTEGER PRIMARY KEY AUTOINCREMENT,
    sign_pub    BLOB NOT NULL,
    fingerprint TEXT NOT NULL,
    version     INTEGER NOT NULL,
    at          INTEGER NOT NULL
);
CREATE INDEX rule_consents_fingerprint ON rule_consents(fingerprint);
CREATE INDEX rule_consents_key ON rule_consents(sign_pub);

-- Days a member may wait for its admission before the server removes it
-- (0: never). `welcome_text` and `start_channel` are absent until set.
INSERT INTO meta (key, value) VALUES ('pending_days', '7');
