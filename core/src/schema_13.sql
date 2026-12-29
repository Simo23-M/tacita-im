-- Version 13. Never edit this file once released: add the next version in store.rs.

-- The nickname of this person, on all their devices. See ADR 0040.
CREATE TABLE nickname (
    id      INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    -- Grows at each change. If two devices make one each, the higher wins.
    version INTEGER NOT NULL,
    -- The device that receives what is written to it, or that made the last change.
    holder  BLOB NOT NULL,
    -- These three are missing when there is none any more.
    relay   TEXT,
    name    TEXT,
    key     BLOB,
    -- The key to change to, if any. It may be in use already.
    next    BLOB,
    -- The last day on which the relay was told, from 1970, or 0 to tell it at once.
    renewed INTEGER NOT NULL DEFAULT 0,
    -- Whether someone else has it now.
    lost    INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Nicknames to give back, and those that are being taken: if this device stops halfway,
-- nobody would know with which key.
CREATE TABLE leaving (
    relay TEXT NOT NULL,
    name  TEXT NOT NULL,
    key   BLOB NOT NULL,
    -- From when, in seconds since 1970.
    since INTEGER NOT NULL,
    PRIMARY KEY (relay, name, key)
) STRICT, WITHOUT ROWID;
