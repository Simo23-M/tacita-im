-- Polls (ADR 0046).

-- What each person has chosen. The row stays if they take it back, for its version.
CREATE TABLE votes (
    message INTEGER NOT NULL REFERENCES messages,
    -- As in reactions.
    author  BLOB NOT NULL,
    -- How many times they have voted: with two devices, the last one counts everywhere.
    version INTEGER NOT NULL,
    -- As in poll.rs.
    choices INTEGER NOT NULL,
    PRIMARY KEY (message, author)
) STRICT, WITHOUT ROWID;
