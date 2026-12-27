-- Version 7. Never edit this file once released: add the next version in store.rs.

-- Groups. Those that this device is in also have a conversation with the same id.
-- What the members agree on is kept by MLS: see device/groups.rs.
CREATE TABLE groups (
    id      BLOB PRIMARY KEY,
    mailbox BLOB NOT NULL UNIQUE REFERENCES mailboxes,
    name    TEXT NOT NULL,
    -- Who must let this device in. NULL once they have.
    inviter BLOB,
    -- How many slots of this epoch turned out to hold something invalid.
    attempt INTEGER NOT NULL DEFAULT 0,
    -- When this device last changed its keys here, in seconds since 1970.
    renewed INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;

-- Everyone who is or was in a group, since their messages remain.
CREATE TABLE people (
    group_id BLOB NOT NULL REFERENCES groups,
    identity BLOB NOT NULL,
    -- How they introduce themselves.
    name     TEXT NOT NULL,
    -- They have said that they are leaving.
    leaving  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (group_id, identity)
) STRICT, WITHOUT ROWID;

-- Groups that contacts have invited this device to.
CREATE TABLE offers (
    group_id     BLOB PRIMARY KEY,
    conversation BLOB NOT NULL REFERENCES conversations,
    name         TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Contacts that this device has invited to a group and that have not answered.
CREATE TABLE invited (
    group_id     BLOB NOT NULL REFERENCES groups,
    conversation BLOB NOT NULL REFERENCES conversations,
    PRIMARY KEY (group_id, conversation)
) STRICT, WITHOUT ROWID;

-- What this device wants to change in a group, in order.
CREATE TABLE changes (
    number   INTEGER PRIMARY KEY,
    group_id BLOB NOT NULL REFERENCES groups,
    change   BLOB NOT NULL
) STRICT;

-- The first of those changes, ready for the slot of the current epoch.
CREATE TABLE claims (
    group_id       BLOB PRIMARY KEY REFERENCES groups,
    commit_message BLOB NOT NULL,
    welcome        BLOB,
    -- What goes into the slot.
    payload        BLOB NOT NULL
) STRICT, WITHOUT ROWID;

-- Messages from epochs that this device has not reached yet.
CREATE TABLE early (
    number   INTEGER PRIMARY KEY,
    group_id BLOB NOT NULL REFERENCES groups,
    message  BLOB NOT NULL
) STRICT;

-- Which member wrote it, only in groups and only if it was not this device.
ALTER TABLE messages ADD COLUMN sender BLOB;
-- The relay has it for at least one recipient.
ALTER TABLE messages ADD COLUMN delivered INTEGER NOT NULL DEFAULT 0;
-- Not something to read, but a note about what happened.
ALTER TABLE messages ADD COLUMN note INTEGER NOT NULL DEFAULT 0;

-- Who the other side is, to recognise them in groups. NULL in groups.
ALTER TABLE conversations ADD COLUMN peer_identity BLOB;
