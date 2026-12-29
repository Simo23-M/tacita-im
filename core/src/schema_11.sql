-- Version 11. Never edit this file once released: add the next version in store.rs.

-- What both sides call a message: see `MessageId` in content.rs. NULL if it is still to be
-- sent, or from before.
ALTER TABLE messages ADD COLUMN id BLOB;
CREATE INDEX messages_by_id ON messages (conversation, id);
-- The other device has said that it has it. See client/receipts.rs.
ALTER TABLE messages ADD COLUMN arrived INTEGER NOT NULL DEFAULT 0;
ALTER TABLE drafts ADD COLUMN id BLOB;
ALTER TABLE requests ADD COLUMN id BLOB;

-- What this device has received and still has to confirm.
CREATE TABLE receipts (
    number       INTEGER PRIMARY KEY,
    conversation BLOB NOT NULL REFERENCES conversations,
    id           BLOB NOT NULL
) STRICT;

-- How this device's owner presents themselves, unless a chat says otherwise. See
-- client/profile.rs.
CREATE TABLE profile (
    id       INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    name     TEXT NOT NULL,
    -- Empty if there is none.
    picture  BLOB NOT NULL DEFAULT x'',
    -- Whether to confirm what arrives.
    receipts INTEGER NOT NULL DEFAULT 1
) STRICT;
INSERT INTO profile (name) SELECT coalesce(
    (SELECT own_name FROM mailboxes WHERE own_name != '' ORDER BY rowid DESC LIMIT 1), '');

-- The pictures of the others.
CREATE TABLE pictures (
    conversation BLOB PRIMARY KEY REFERENCES conversations,
    -- Changes with the picture.
    tag          BLOB NOT NULL,
    data         BLOB NOT NULL
) STRICT, WITHOUT ROWID;

-- The relays to propose for new chats. See client/relays.rs.
CREATE TABLE relays (
    number  INTEGER PRIMARY KEY,
    address TEXT NOT NULL UNIQUE,
    -- Proposed before the others. At most one.
    main    INTEGER NOT NULL DEFAULT 0,
    -- Removed by this device's owner, so that nothing adds it again by itself.
    hidden  INTEGER NOT NULL DEFAULT 0
) STRICT;
-- Those from before ADR 0011 have no key, and cannot be used.
INSERT INTO relays (address) SELECT relay FROM mailboxes WHERE relay LIKE '%@%'
    GROUP BY relay ORDER BY max(rowid) DESC;
