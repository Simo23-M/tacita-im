-- Being told of what was edited (ADR 0047).

-- Whether its author has changed it since this person read it, and they have not come back
-- to the chat yet.
ALTER TABLE messages ADD COLUMN revised INTEGER NOT NULL DEFAULT 0;

CREATE INDEX revised_messages ON messages (conversation, number) WHERE revised;
