# 0039: One person, several devices

Status: accepted for development

## Context

People want the same chats on a phone and on a computer. A chat was an MLS group of two
devices, and an identity was the key of one device. A server that knew the devices of each
account would solve it, but it would also know who has which, and could add one silently
([threat model](../threat-model.md)).

## Decision

**The first device is the identity of the person.** It signs for each of the others, up to
five in all. What the contacts see and compare is always the first one's key. A new device
does not change the safety codes, and nobody but the first can add one.

**A device is linked with a code and eight digits.** The first shows a code. The new one,
which must not have chats of its own, presents itself with it. Both show the same digits,
made from the two keys, and the owner says yes on the first. The code stops working when it
leaves the screen.

**Each device has its own keys.** Nothing secret is copied. In a group each device is a
member, and a chat of two people gets a second MLS group, the *circle*, with all the devices
of both. The chat keeps its history and its name. Rules checked by every member say that
each person decides only about their own devices, that no third person can enter a circle, and
that whoever removes a person from a group removes all their devices.

**The other side is told.** A line in the chat says that someone reads from one more device,
and the details say from how many.

**The devices of a person have a group of their own,** where they tell each other what the
contacts do not say to all: the chats there are, names, what was read, what was deleted, the
profile. There the first device also sends the messages from before, so the history is on the
new one too.

**A call rings on all of them.** Each has its own room and key, derived from those of the
call: with the same key two devices would write different packets with the same nonce. The
first to answer or decline decides, and the others stop.

**A removed device deletes everything** as soon as it finds out, and the others change the
keys at once.

## Alternatives

- **The same keys on all the devices:** simpler, and wrong. MLS wants each key used by one
  device only, and a stolen one could not be told from the others.
- **A key for the account, above the devices:** the first device could be lost without
  consequences, but the key would have to be written down somewhere. For losing them all there is now
  a [recovery key](0042-recovery-keys.md).
- **The phone passes everything on, as with a [browser](0033-browser.md):** nothing would
  arrive while it is off.
- **One group for each pair of devices:** with five and five every message would be sent
  twenty-five times.

## Consequences

- **If the first device is lost, the others go on, but can neither add nor remove devices.**
- **A thief who keeps a removed device offline keeps what was already there.** It receives
  nothing more.
- Both people must have updated the app. Until then whoever has the old one goes on talking
  with the first device only, which passes everything on to the others. What is written on the
  others waits.
- Of the old photos, only those that the relay still has can be opened on a new device.
  Photos to open once are never copied.
- The [public id](0027-public-ids.md), its requests, the unused invites, the stickers and the
  list of relays belong to each device.
- Companies have one device.
- The relay sees how many devices are called, because their rooms are created together, and
  that a message goes to more queues.
