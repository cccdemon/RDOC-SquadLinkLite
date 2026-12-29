-- Protocol 14, part 1: self-assignable roles, the questions a member
-- answers to pick them, and the right to set that up.

-- A member gives such a role to itself by answering a question and drops
-- it itself. Only a role that passes `may_self_assign` is marked.
ALTER TABLE roles ADD COLUMN self_assign INTEGER NOT NULL DEFAULT 0 CHECK (self_assign IN (0, 1));

-- perm::MANAGE_ONBOARDING (bit 21) for owner and admin. Roles an operator
-- made are left as they are.
UPDATE roles SET perms = perms | 2097152 WHERE id IN ('owner', 'admin');

CREATE TABLE questions (
    id       TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    title    TEXT NOT NULL,
    hint     TEXT NOT NULL,
    multi    INTEGER NOT NULL CHECK (multi IN (0, 1)),
    at_join  INTEGER NOT NULL CHECK (at_join IN (0, 1))
);

CREATE TABLE answers (
    id          TEXT PRIMARY KEY,
    question_id TEXT NOT NULL REFERENCES questions(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    title       TEXT NOT NULL,
    hint        TEXT NOT NULL
);
CREATE INDEX answers_question ON answers(question_id, position);

-- The roles choosing an answer gives. A deleted role leaves the answer.
CREATE TABLE answer_roles (
    answer_id TEXT NOT NULL REFERENCES answers(id) ON DELETE CASCADE,
    role_id   TEXT NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    PRIMARY KEY (answer_id, role_id)
);

-- What each member chose. Leaving is a soft delete: the store removes
-- these rows itself then.
CREATE TABLE user_answers (
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    answer_id TEXT NOT NULL REFERENCES answers(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, answer_id)
);

-- Counts the saves of the questions; a draft names the one it was made from.
INSERT INTO meta (key, value) VALUES ('questions_rev', '0');
