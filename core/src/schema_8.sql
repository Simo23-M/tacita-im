-- Version 8. Never edit this file once released: add the next version in store.rs.

-- Those whose codes this device's owner has compared.
CREATE TABLE verified (
    identity BLOB PRIMARY KEY
) STRICT, WITHOUT ROWID;

-- The domain that this device speaks for, if it is a company's.
CREATE TABLE company (
    id      INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    domain  TEXT NOT NULL,
    proof   BLOB NOT NULL,
    -- When it was last checked, in seconds since 1970.
    checked INTEGER NOT NULL
) STRICT;

-- When this device last proved its domain here. 0 if it never did.
ALTER TABLE conversations ADD COLUMN proved INTEGER NOT NULL DEFAULT 0;
-- The domain that the other side has proved, and until when to believe it. A chat that
-- has ever been with a company keeps its limits.
ALTER TABLE conversations ADD COLUMN company TEXT;
ALTER TABLE conversations ADD COLUMN believed INTEGER NOT NULL DEFAULT 0;

-- This device no longer receives here, and only keeps the messages.
ALTER TABLE mailboxes ADD COLUMN blocked INTEGER NOT NULL DEFAULT 0;
