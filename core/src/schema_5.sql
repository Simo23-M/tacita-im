-- Version 5. Never edit this file once released: add the next version in store.rs.

-- This device's latest renewal in a conversation, sent with every message until the
-- other side shows that it has arrived. See device.rs.
CREATE TABLE renewals (
    conversation BLOB PRIMARY KEY,
    renewal      BLOB NOT NULL
) STRICT;
