-- Version 10. Never edit this file once released: add the next version in store.rs.

-- Texts written before the other side could be written to. See client/drafts.rs.
CREATE TABLE drafts (
    number   INTEGER PRIMARY KEY,
    mailbox  BLOB NOT NULL REFERENCES mailboxes,
    -- When it was written, in seconds since 1970.
    time     INTEGER NOT NULL,
    -- As encoded by content.rs.
    content  BLOB NOT NULL,
    -- The envelope of the request that carries it. NULL if it is still to be sent.
    envelope BLOB
) STRICT;
CREATE INDEX drafts_by_mailbox ON drafts (mailbox, number);

-- Whom this device has asked for a chat here. Nobody else can start it.
ALTER TABLE mailboxes ADD COLUMN asked BLOB;

-- Where anyone who has this device's public id can write, if it has one.
CREATE TABLE public_id (
    id      INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    mailbox BLOB NOT NULL REFERENCES mailboxes
) STRICT;

-- What has arrived there and waits for an answer. See client/requests.rs.
CREATE TABLE requests (
    number   INTEGER PRIMARY KEY,
    identity BLOB NOT NULL UNIQUE,
    -- How they introduce themselves. Nobody has checked it.
    name     TEXT NOT NULL,
    text     TEXT NOT NULL,
    -- To answer with.
    invite   BLOB NOT NULL,
    -- When it arrived, in seconds since 1970.
    time     INTEGER NOT NULL,
    seen     INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Whose requests are thrown away without a word.
CREATE TABLE unwanted (
    identity BLOB PRIMARY KEY
) STRICT, WITHOUT ROWID;
