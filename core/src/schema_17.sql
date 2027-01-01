-- Editing and mentioning, keeping chats in their place, and bringing back a copy of them
-- (ADR 0045).

-- How many times its author has changed a message.
ALTER TABLE messages ADD COLUMN edits INTEGER NOT NULL DEFAULT 0;
-- Whether it calls for the attention of this person by name.
ALTER TABLE messages ADD COLUMN mentioned INTEGER NOT NULL DEFAULT 0;

-- 0: in the list with the others. 1: above them. 2: put away, until something arrives.
ALTER TABLE mailboxes ADD COLUMN place INTEGER NOT NULL DEFAULT 0;

-- Set if the chat comes from a copy: the id that it had. It can only be read, nothing
-- arrives here, and the relay does not know this mailbox.
ALTER TABLE mailboxes ADD COLUMN restored BLOB;
