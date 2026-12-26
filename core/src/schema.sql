-- Version 1. OpenMLS keeps its own tables, all named openmls_*.
-- Never edit this file once released: add the next version in store.rs.

-- One row: which signature key is this device's identity.
CREATE TABLE device (
    id       INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    identity BLOB NOT NULL
) STRICT;

CREATE TABLE mailboxes (
    queue       BLOB PRIMARY KEY,
    relay       TEXT NOT NULL,
    read_key    BLOB NOT NULL,
    private_key BLOB NOT NULL,
    public_key  BLOB NOT NULL,
    -- Set while an invite to this mailbox is waiting to be used.
    key_package BLOB
) STRICT;

CREATE TABLE conversations (
    id      BLOB PRIMARY KEY,
    mailbox BLOB NOT NULL UNIQUE REFERENCES mailboxes,
    -- The other side's destination. Missing until they have sent it.
    peer    TEXT
) STRICT;

CREATE TABLE messages (
    number       INTEGER PRIMARY KEY,
    conversation BLOB NOT NULL REFERENCES conversations,
    outgoing     INTEGER NOT NULL,
    -- When this device wrote or received it, in seconds since 1970.
    time         INTEGER NOT NULL,
    -- As encoded by content.rs.
    content      BLOB NOT NULL
) STRICT;
CREATE INDEX messages_by_conversation ON messages (conversation, number);

CREATE TABLE outbox (
    number  INTEGER PRIMARY KEY,
    id      BLOB NOT NULL UNIQUE,
    address TEXT NOT NULL,
    payload BLOB NOT NULL
) STRICT;

-- Ids of the envelopes received recently.
CREATE TABLE inbox (
    number INTEGER PRIMARY KEY,
    id     BLOB NOT NULL UNIQUE
) STRICT;
