-- Version 1. Never edit this file once released: add a migration instead.
-- Days are counted from 1970: exact times would say more than the relay needs.

CREATE TABLE queues (
    id       BLOB PRIMARY KEY,
    -- SHA-256 of the read key, so that a stolen copy cannot be used to read.
    read_key BLOB NOT NULL,
    -- The last day on which the owner asked for envelopes.
    used     INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX queues_by_day ON queues (used);

CREATE TABLE envelopes (
    number  INTEGER PRIMARY KEY,
    queue   BLOB NOT NULL REFERENCES queues ON DELETE CASCADE,
    id      BLOB NOT NULL,
    arrived INTEGER NOT NULL,
    payload BLOB NOT NULL,
    UNIQUE (queue, id)
) STRICT;
CREATE INDEX envelopes_in_order ON envelopes (queue, number);
CREATE INDEX envelopes_by_day ON envelopes (arrived);
