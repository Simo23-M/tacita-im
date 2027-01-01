# 0045: Editing, forwarding, mentioning, finding and keeping chats

- Status: accepted
- Date: 2026-12-30

## Context

A chat that is used every day needs small things: correcting a word, passing on a message, calling
someone by name, keeping the important chats at hand, finding what was said, and not losing it all
with the phone. Each of them can tell someone more than it should.

## Decision

### Editing

**An edit is an [act](0043-acts.md)** that names the message and carries the new words. Only the
author's is obeyed. Texts can be edited, and what is written with a photo or a document.

**The highest version wins,** and with the same version the greater text, so two devices that edit
at the same time agree in the end. A message that was edited says so, always. The old words are not kept. Editing was at first without a time limit, and nobody
was told of it: [0047](0047-telling-of-edits.md) changes both.

### Forwarding

**What is forwarded says that it is, but not from where or from whom.** The person who wrote it
agreed to be read in one chat only. A file is encrypted and sent again with a new key: were the old one
reused, the relay could see that the same file goes to other people.

It goes to all the chosen chats or to none. What is to be opened once, or disappears, cannot be forwarded.

### Mentions

**A mention names an identity, not a name,** and only of members of the group. The text shows the
name that the member gave themselves: what this person calls them in private stays private. Whoever is mentioned is
notified even if the group is quiet.

### Where a chat is

**Pinned and archived chats are a choice of this person,** shared with their other devices and with
nobody else. An archived chat comes back when something is written there, unless it is muted.

### Finding messages

**The search happens on the device.** The core reads the database, already encrypted, from the newest message: all the words must be
there, whatever the accents and capitals. There is no index: it would be one more place where the
words of a deleted message could remain. The nickname search is the only one that a relay sees, so it has a button of
its own.

### A copy of the chats

**A copy is a file that only its key opens.** The key is random, new for each file, shown once and never
stored. A password chosen by a person could be guessed offline by whoever finds the file. The file is
encrypted with ChaCha20-Poly1305 in blocks that carry their number and which is the last, so a file
that is cut, reordered or changed is refused, and nothing is brought back.

**It holds what was said, not who one is.** No key of the account, of a chat or of a file still on a
relay is in it. Two devices with the same MLS state would break the encryption of both, and the
[recovery key](0042-recovery-keys.md) already brings back the account.

**So the chats that come back can only be read.** They stand beside those that are there, and say that they are from a
copy. One that is still there is left as it is. They never say that someone is verified, because
anyone can write a file.

**What should not last is not copied:** messages that disappear, and photos to open once.

**It is made by hand,** and saved where the person wants. A copy sent somewhere every night would be
handier, and would also tell that place when and how much one writes.

## Alternatives

- **Editing by deleting and writing again:** loses the place, the answers and the reactions.
- **Saying who wrote what is forwarded:** nothing could prove it, and it would tell on them.
- **An index for the search:** needed only with far more messages than a person writes.
- **Copying the database as it is:** simpler, and dangerous if both are used.

## Consequences

- Whoever is offline, or modifies the app, can still have the words from before an edit.
- An older app shows that a message of a newer version has arrived in place of what it does not know.
- Whoever has the file and its key reads everything in it, for ever.
- Files of a copy made without them are lost, and shown as such.
- A copy does not update itself: what is written afterwards is not in it.
- A linked [browser](0033-browser.md) can search and edit, but not make a copy.
