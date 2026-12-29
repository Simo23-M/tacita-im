-- Version 14. Never edit this file once released: add the next version in store.rs.

-- The global relay that this device's owner has chosen, if the app has none of its own. See
-- ADR 0041.
CREATE TABLE global (
    id    INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    relay TEXT NOT NULL
) STRICT;

-- What a relay keeps to give this person their user back. See ADR 0042. The recovery key
-- itself is not here: only what is derived from it.
CREATE TABLE recovery (
    id     INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    relay  TEXT NOT NULL,
    -- Under which number the relay keeps it.
    place  BLOB NOT NULL,
    -- Encrypts it.
    seal   BLOB NOT NULL,
    -- With which it is held there, and the one to change to, if any.
    key    BLOB NOT NULL,
    next   BLOB,
    -- The hash of what the relay has. NULL if it must be told again.
    saved  BLOB,
    -- Whether the user has been recovered on another device, which now holds it.
    moved  INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Those that a relay must delete.
CREATE TABLE old_recoveries (
    place BLOB NOT NULL,
    key   BLOB NOT NULL,
    relay TEXT NOT NULL,
    PRIMARY KEY (place, key)
) STRICT, WITHOUT ROWID;

-- When the user was recovered here, in seconds since 1970, or 0: the chats from before are
-- gone, and the contacts must know.
ALTER TABLE device ADD COLUMN restarted INTEGER NOT NULL DEFAULT 0;

-- Since when, or 0 if it is from before this was noted.
ALTER TABLE conversations ADD COLUMN began INTEGER NOT NULL DEFAULT 0;
