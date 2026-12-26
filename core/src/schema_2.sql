-- Version 2. Never edit this file once released: add the next version in store.rs.

-- What the owner of this device calls the other side. Never sent.
ALTER TABLE mailboxes ADD COLUMN name TEXT NOT NULL DEFAULT '';

-- Which message in the history an envelope carries, if any.
ALTER TABLE outbox ADD COLUMN message INTEGER REFERENCES messages;
CREATE INDEX outbox_by_message ON outbox (message);
