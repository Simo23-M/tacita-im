-- Version 9. Never edit this file once released: add the next version in store.rs.

-- The files of messages, on their way or already here. See client/files.rs.
CREATE TABLE files (
    message INTEGER PRIMARY KEY REFERENCES messages,
    size    INTEGER NOT NULL,
    key     BLOB NOT NULL,
    -- Allows erasing the parts from the relay. NULL if this device must not, or has.
    erase   BLOB,
    -- 0 being sent, 1 not asked for, 2 being fetched, 3 here, 4 no longer on the relay.
    state   INTEGER NOT NULL,
    -- How many parts have been sent, fetched or, if it is here, erased.
    done    INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX files_by_state ON files (state);

CREATE TABLE parts (
    message INTEGER NOT NULL REFERENCES files,
    number  INTEGER NOT NULL,
    data    BLOB NOT NULL,
    PRIMARY KEY (message, number)
) STRICT;

-- Stickers that this device's owner has kept, the last used first.
CREATE TABLE stickers (
    id     INTEGER PRIMARY KEY,
    -- SHA-256 of the data: each is kept once.
    hash   BLOB NOT NULL UNIQUE,
    format INTEGER NOT NULL,
    width  INTEGER NOT NULL,
    height INTEGER NOT NULL,
    used   INTEGER NOT NULL,
    data   BLOB NOT NULL
) STRICT;
