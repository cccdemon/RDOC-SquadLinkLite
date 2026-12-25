-- Singularity part 4a, replies: a message may answer another message of the
-- same channel. Only the id is stored; what the reply shows of the answered
-- message is read from that message, so an edit or a deletion there shows
-- in every answer.
ALTER TABLE messages ADD COLUMN reply_id TEXT;
