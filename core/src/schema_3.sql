-- Version 3. Never edit this file once released: add the next version in store.rs.

-- The last message its owner has seen. Those after it are unread.
ALTER TABLE mailboxes ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
UPDATE mailboxes SET seen = (SELECT coalesce(max(number), 0) FROM messages);
