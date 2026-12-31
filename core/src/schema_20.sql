-- What is behind the messages of a chat (ADR 0048).

-- At most one for each chat, and it goes away with it.
CREATE TABLE wallpapers (
    mailbox BLOB PRIMARY KEY REFERENCES mailboxes ON DELETE CASCADE,
    -- The name of one that comes with the app. Missing for a photo.
    design  TEXT,
    -- Changes with the photo.
    tag     BLOB,
    -- A JPEG.
    photo   BLOB,
    CHECK ((design IS NULL) = (photo IS NOT NULL) AND (tag IS NULL) = (photo IS NULL))
) STRICT;
