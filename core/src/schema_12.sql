-- Version 12. Never edit this file once released: add the next version in store.rs.

-- Several devices for one person. See ADR 0039.

-- Whose device this is, if it is not their first, and what that one has signed.
ALTER TABLE device ADD COLUMN person BLOB;
ALTER TABLE device ADD COLUMN signature BLOB;

-- 0: a group. 1: the chat of two people, for all their devices. 2: this person's devices.
ALTER TABLE groups ADD COLUMN kind INTEGER NOT NULL DEFAULT 0;
-- With kind 1, the chat that its messages belong to. It has another id than this group,
-- because it began as an MLS group of two devices.
ALTER TABLE groups ADD COLUMN contact BLOB REFERENCES conversations;
-- With kind 1, whether both people are in it. Until then it is of no use for writing.
ALTER TABLE groups ADD COLUMN ready INTEGER NOT NULL DEFAULT 0;
-- With kind 1, when this device last asked the other side to enter, in seconds since 1970.
ALTER TABLE groups ADD COLUMN offered INTEGER NOT NULL DEFAULT 0;
CREATE INDEX groups_by_contact ON groups (contact);

-- With which the other devices of this person can be let into a group, until they are.
CREATE TABLE spare_keys (
    group_id    BLOB NOT NULL,
    identity    BLOB NOT NULL,
    key_package BLOB NOT NULL,
    PRIMARY KEY (group_id, identity)
) STRICT, WITHOUT ROWID;

-- Devices that their owner has removed. What was signed for them no longer counts.
CREATE TABLE former_devices (
    identity BLOB PRIMARY KEY
) STRICT, WITHOUT ROWID;

-- Where a new device of this person can present itself, while the code is on the screen.
CREATE TABLE linking (
    id      INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    mailbox BLOB NOT NULL REFERENCES mailboxes
) STRICT;

-- The devices that have, and wait for a yes or, after it, to be let in.
CREATE TABLE candidates (
    number      INTEGER PRIMARY KEY,
    identity    BLOB NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    destination TEXT NOT NULL,
    approved    INTEGER NOT NULL DEFAULT 0
) STRICT;

-- The same seen from the new device: whom it has asked, and where it waits.
CREATE TABLE joining (
    id          INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    mailbox     BLOB NOT NULL REFERENCES mailboxes,
    destination TEXT NOT NULL,
    person      BLOB NOT NULL,
    name        TEXT NOT NULL
) STRICT;

-- What another device of this person has said about messages that are not here yet: they
-- travel by other roads. As encoded by sync.rs, in the order of arrival.
CREATE TABLE foretold (
    number  INTEGER PRIMARY KEY,
    message BLOB NOT NULL,
    sync    BLOB NOT NULL
) STRICT;
CREATE INDEX foretold_by_message ON foretold (message);

-- Mailboxes that the app must not show: not of a chat, or not the one that names it.
CREATE VIEW inner_mailboxes AS
    SELECT mailbox FROM public_id
    UNION ALL SELECT mailbox FROM linking
    UNION ALL SELECT mailbox FROM joining
    UNION ALL SELECT mailbox FROM groups WHERE kind = 2
    UNION ALL SELECT mailbox FROM groups WHERE kind = 1
        AND mailbox NOT IN (SELECT mailbox FROM conversations);

-- The chats of two people in which one can write now.
CREATE VIEW writable AS
    SELECT id FROM conversations WHERE NOT closed
        AND (peer IS NOT NULL OR id IN (SELECT contact FROM groups WHERE ready));

-- Leaves room before the messages of now for older ones, which come from another device.
-- See `FIRST_NUMBER` in client.rs.
PRAGMA defer_foreign_keys = ON;
UPDATE messages SET number = number + 1099511627776;
UPDATE outbox SET message = message + 1099511627776;
UPDATE files SET message = message + 1099511627776;
UPDATE parts SET message = message + 1099511627776;
UPDATE mailboxes SET seen = seen + 1099511627776;
