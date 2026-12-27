-- Version 4. Never edit this file once released: add the next version in store.rs.

-- The other side has deleted the chat and its queue.
ALTER TABLE conversations ADD COLUMN closed INTEGER NOT NULL DEFAULT 0;

-- The chat this envelope belonged to is gone: if its queue is too, forget it.
ALTER TABLE outbox ADD COLUMN orphan INTEGER NOT NULL DEFAULT 0;

-- Queues of deleted chats that the relay must still delete.
CREATE TABLE retired (
    queue    BLOB PRIMARY KEY,
    relay    TEXT NOT NULL,
    read_key BLOB NOT NULL
) STRICT;
