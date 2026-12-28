-- Version 2. Never edit this file once released: add a migration instead.

-- Slots, each written once and by whoever comes first. See ADR 0022.
CREATE TABLE slots (
    id      BLOB PRIMARY KEY,
    arrived INTEGER NOT NULL,
    payload BLOB NOT NULL
) STRICT;
CREATE INDEX slots_by_day ON slots (arrived);
