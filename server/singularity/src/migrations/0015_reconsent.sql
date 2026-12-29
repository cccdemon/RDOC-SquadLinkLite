-- Protocol 14, part 3: a new version of the rules may ask every member,
-- with a deadline.

-- Until when every member must consent to this version; NULL: it asks
-- new members only. `meta.rules_enforced` (absent until the first time)
-- is the version whose deadline the server carried out.
ALTER TABLE rule_versions ADD COLUMN due_at INTEGER;
