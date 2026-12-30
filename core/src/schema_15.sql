-- Deleting messages and reacting to them, muting chats (ADR 0043).

-- The numbers given to messages so far, at both ends. One that has been deleted must not be
-- given again: it would seem already read.
CREATE TABLE numbering (
    id    INTEGER PRIMARY KEY CHECK (id = 1) DEFAULT 1,
    first INTEGER NOT NULL,
    last  INTEGER NOT NULL
) STRICT;
INSERT INTO numbering (first, last)
    SELECT coalesce(min(number), 1099511627776 + 1), coalesce(max(number), 1099511627776)
    FROM messages;

-- Who has reacted to a message, and how.
CREATE TABLE reactions (
    message INTEGER NOT NULL REFERENCES messages,
    -- Empty for this person, a zero for the other side of a chat between two, or else the
    -- identity of a member.
    author  BLOB NOT NULL,
    emoji   TEXT NOT NULL,
    PRIMARY KEY (message, author)
) STRICT, WITHOUT ROWID;

-- What someone has done with a message that is not here yet.
CREATE TABLE early_acts (
    number       INTEGER PRIMARY KEY,
    conversation BLOB NOT NULL REFERENCES conversations,
    -- As the others call it.
    message      BLOB NOT NULL,
    -- As in reactions.
    author       BLOB NOT NULL,
    -- As encoded by act.rs.
    act          BLOB NOT NULL
) STRICT;
CREATE INDEX early_acts_by_message ON early_acts (conversation, message);

-- Until when not to notify what arrives, in seconds since 1970. Zero if it is not muted.
ALTER TABLE mailboxes ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;

-- How many messages of each side have been deleted here. The limits of companies count them.
ALTER TABLE conversations ADD COLUMN gone_ours INTEGER NOT NULL DEFAULT 0;
ALTER TABLE conversations ADD COLUMN gone_theirs INTEGER NOT NULL DEFAULT 0;

-- Whether anything has come from the other side. Until then, whoever has accepted an invite
-- cannot know if someone else had used it before.
ALTER TABLE conversations ADD COLUMN answered INTEGER NOT NULL DEFAULT 1;
