-- Version 3. Never edit this file once released: add a migration instead.

-- Names by which people are found. See ADR 0040.
CREATE TABLE names (
    -- Derived from the name: this relay never receives the name itself.
    id      BLOB PRIMARY KEY,
    -- SHA-256 of the key of whoever holds it.
    key     BLOB NOT NULL,
    -- The last day on which they said that they still want it.
    renewed INTEGER NOT NULL,
    payload BLOB NOT NULL
) STRICT;
CREATE INDEX names_by_day ON names (renewed);
