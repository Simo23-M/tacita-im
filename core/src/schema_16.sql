-- Messages that disappear, and locking the app (ADR 0044).

-- How long the messages written in a chat from now on last, in seconds. Zero for ever.
ALTER TABLE conversations ADD COLUMN lasting INTEGER NOT NULL DEFAULT 0;

-- The same for a message: whoever wrote it has decided. Zero for ever.
ALTER TABLE messages ADD COLUMN lasting INTEGER NOT NULL DEFAULT 0;
-- When it disappears from this device, in seconds since 1970. Missing until it has been
-- read.
ALTER TABLE messages ADD COLUMN expires INTEGER;
CREATE INDEX messages_by_expiry ON messages (expires) WHERE expires IS NOT NULL;

-- What opens the app again after its owner has left it, if they have chosen a code.
CREATE TABLE app_lock (
    id       INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    salt     BLOB NOT NULL,
    -- What comes from the code: see lock.rs.
    hash     BLOB NOT NULL,
    -- After how many seconds without its owner it locks.
    after    INTEGER NOT NULL,
    -- Whether what the system uses to recognise them, such as a fingerprint, is enough.
    system   INTEGER NOT NULL,
    -- Wrong codes since the last right one, and until when to refuse any, in seconds since
    -- 1970.
    failures INTEGER NOT NULL DEFAULT 0,
    until    INTEGER NOT NULL DEFAULT 0
) STRICT;
