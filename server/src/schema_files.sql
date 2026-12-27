-- Version 1. Never edit this file once released: add a migration instead.

-- Parts of files, each written once. See ADR 0024.
CREATE TABLE parts (
    id        BLOB PRIMARY KEY,
    -- SHA-256 of the key that allows deleting it early.
    erase_key BLOB NOT NULL,
    -- In days since 1970.
    arrived   INTEGER NOT NULL,
    payload   BLOB NOT NULL
) STRICT;
CREATE INDEX parts_by_day ON parts (arrived);
