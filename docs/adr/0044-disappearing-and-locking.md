# 0044: Messages that disappear, and locking the app

- Status: accepted
- Date: 2026-12-30

## Context

What stays on a device can be read by whoever gets hold of it, even years later. Two things make
that less likely: keeping less, and closing the app to those who pick up a phone that is already
unlocked. Both are easily taken for more than they are.

## Decision

### Messages that disappear

**Each message says how long it lasts,** and each device removes it by itself. Nothing has to
arrive for that to happen, and changing the time of a chat does not touch what was already written.

**The time starts when the message is read,** on each device of each person. For whoever wrote it, it
starts when it is written. If it started at the same moment for everybody, someone who was offline
would never see it. When a person reads on one device, their others count from then too.

**Between two people either can change it,** from any device, and both see who did. **In a group only
administrators can.** There the time is one of the rules that MLS keeps the same for everybody, as
[the other rules](0022-groups.md): whoever joins later knows it, and the relay cannot see it.

**A group waits for old versions.** A member whose app does not know this time would keep the
messages, and could not even follow the change of the rules. Each device declares that it knows, and
until all do the app refuses to change it and says why. Between two people the older app shows that something of a newer version has arrived.

**It is a promise of the app, not of physics.** Whoever reads can copy, photograph or use a
modified app, as with [deleting](0043-acts.md). The app says so where the time is chosen.

**The time is put around the content,** in an envelope of *extras*: optional facts about any
message, each with its number, which a device ignores if it does not know them. Later facts will not need a new
version of everything.

### Locking the app

**The lock is a door in front of the screens.** It is not what encrypts the database, whose key stays
in the [system's store](0010-local-storage.md). If it were, with the app locked no message could
arrive, nobody could be notified and no call could ring. It protects from those who pick up an
unlocked phone, not from those who take it apart: that is what the lock of the phone is for.

**A code of 4 to 32 digits opens it,** and a fingerprint or face too if the person wants, on Android.
Only its PBKDF2-HMAC-SHA256 with 210,000 rounds is stored. After four wrong attempts each one more
makes you wait, from 30 seconds doubling up to an hour. The count is stored, so that closing the app
does not reset it.

**Changing or removing the code needs the code.** A fingerprint is not enough: otherwise whoever can
make someone touch the phone once could keep the way in.

**It locks after a time chosen by the person:** on a phone, counted from when the app is left; on a
computer, where windows stay open all day, from the last key or movement. If the clock has gone
back, it locks.

**Calls stay above it,** as they are above the lock of a phone. While it is locked the chats behind it count
as not being looked at: messages are not marked as read, and notifications go on.

**A forgotten code cannot be recovered.** The app's data can be deleted, and the account brought
back with a [recovery key](0042-recovery-keys.md). No back door is possible without giving it to
others too.

**A [browser](0033-browser.md) has no lock.** It goes on working while the app on the phone is
locked, and is closed by closing the page.

## Alternatives

- **One time for all, counted from the sending:** simpler, but people who are often offline would lose
  messages.
- **Announcing the time of a group with a message:** members who join later, or who miss it, would
  disagree with the others.
- **Encrypting the database with the code:** a few digits can be guessed offline in seconds, whatever
  the number of rounds, so it would promise much more than it gives.

## Consequences

- A message never read never disappears from that device.
- Files being sent stay until they have left. Those on the relay expire
  [as always](0025-files.md).
- On a computer whoever has the user's session open can read the store of keys, and so the
  database: there the lock only stops the curious.
