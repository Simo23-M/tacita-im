# 0042: Recovery keys

- Status: accepted
- Date: 2026-12-29

## Context

Whoever loses every device loses their [user](0041-users.md): the nickname stays taken for
good, and for their contacts a new device is a stranger. A phone in
the sea should not be the end of a person.

Nothing can be asked of the relay here. It does not know who people are, so it cannot decide who
is telling the truth.

## Decision

**A key gives the user back.** The first device creates it when its owner wants, and proposes it
right after they register. It is 128 random bits and a checksum, written as 28 letters and
numbers in groups of four, without those that look alike. It is shown once. The device keeps only
what is derived from it.

**What comes back is who one is:** the identity, so that contacts still see the same code and the
badge of those they have compared; the nickname, with the keys that hold it; and the name. **What
does not come back is what one has:** chats, groups and picture. They are only on the devices, and
copying them elsewhere would be another decision.

**The backup is on the global relay, as if it were a nickname.** From the key and the address of the
relay come its place and the key that seals it. For the relay it is one more record among the
nicknames, so nothing new was needed there, and it cannot be connected to a nickname. It is saved
again when what it says changes, before the change is told to anyone.

**One device at a time.** The backup contains the key with which the relay holds it, and whoever
uses it replaces that key. The lost device, if it comes back on, asks at every start and finds out:
it stops being the user, says so, and can only be read. This is not a protection against a thief,
who can keep it off the network.

**Contacts begin again.** Their chat was with a device that is no longer there, and MLS rightly does
not let another take its place. The record of the nickname says when the person began again: whoever
looks for them has the chats from before then closed, and can write anew. If instead it is they who
write, accepting their request closes the chat that there was before it. The new chat keeps the name
that the contact had given them.

**Another key** makes the last one useless, and so does deleting the user.

## Consequences

- **Whoever has the key can become that person,** and their contacts would not notice from the code.
  The screen says to keep it on paper or in a password manager.
- Only a device without chats can use a key, and only with the same global relay.
- The other devices of the person were linked by the lost one. If they are still there they must be
  erased, and linked again to the new one.
- In groups an administrator must remove the person and add them again. If they were
  the only administrator nobody can, and the others must create another group.
- A request that someone had sent to the lost device, and that nobody had answered, stays without an
  answer. They must delete it before writing again.
- The relay knows how many records there are, and could tell the backups by their length. It sees
  the IP address that saves both the nickname and the backup.
- If the app is closed after the relay has received a backup and before the device has noted it, a
  record remains that nobody can use. The relay forgets it like every nickname that is not renewed,
  unless it was started with `--global`.
