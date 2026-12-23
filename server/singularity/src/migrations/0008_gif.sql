-- Singularity part 4c, GIF search: a message may carry a reference to a GIF
-- at the provider (JSON of `GifRef`). Only the reference; the picture is
-- never stored here.
ALTER TABLE messages ADD COLUMN gif TEXT;
