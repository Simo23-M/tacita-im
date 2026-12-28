-- Version 6. Never edit this file once released: add the next version in store.rs.

-- How the owner of this device introduces themselves in this chat. Empty if they do not.
ALTER TABLE mailboxes ADD COLUMN own_name TEXT NOT NULL DEFAULT '';

-- How the other side introduces itself. Nobody has checked it.
ALTER TABLE conversations ADD COLUMN peer_name TEXT NOT NULL DEFAULT '';
