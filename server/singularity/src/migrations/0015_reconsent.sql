-- Protocol 14, part 3: a new version of the rules may ask every member,
-- with a deadline.

-- Until when every member must consent to this version; NULL: it asks
-- new members only. The server carries a reached deadline out on every
-- tick of its clock; nothing records that it did.
ALTER TABLE rule_versions ADD COLUMN due_at INTEGER;
