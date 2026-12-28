# 0031: Group calls

Status: accepted for development

## Context

A group ([ADR 0022](0022-groups.md)) wants to speak. A call between two people
([ADR 0028](0028-calls.md)) has a caller, a callee and two seats. In a group people come and
go, whoever started may leave first, and the group itself may change meanwhile.

## Decision

**Voice only, for now.** Pictures of many people need several sizes of each, and a relay that
chooses which to pass to whom. The packets leave room for them.

**A call is a room with 32 seats.** The relay passes each packet to everyone else in the
room, without knowing who they are. Whoever is in the room is in the call. It is over when
nobody is there.

**An MLS message in the group says which room.** It carries no key. Everyone finds the key
in the group itself, with the MLS exporter, for that room and for the present epoch.

**The key follows the group.** When somebody is added or removed the epoch changes, and the
key with it. Whoever has been removed hears nothing more, even if they stay in the room. The
previous key is still accepted for 30 seconds, for the voices of those who have not seen the
change yet.

**Every packet is signed.** All members know the same key, so any of them could speak as
another. Each device makes an Ed25519 key for each time it enters, and its identity in the
group vouches for it, once a second for those who have just arrived. Only members count.

| Moment | How long |
|---|---|
| The phone rings | 45 s, only while somebody is there |
| Looking for somebody before giving up | 10 s |
| Someone who says nothing, not even that they are there | 10 s, then they have gone |
| One who loses the relay | 30 s, trying to come back |
| Alone in the call | 5 minutes, then it ends |

**Whoever does not answer can enter later.** The chat shows the call, with a button to join,
until the relay says that the room is empty. Whoever is in another call finds it there too.

**Two calls that start together become one.** Everyone moves to the room with the lower
number.

**Two pieces of sound travel in each packet,** 40 ms, so that the signature costs half as much.
All packets with a voice have the same size, as in ADR 0028.

**The voice is not compressed more than between two people.** It already takes 32 kbit/s with
Opus. With half as much each packet would be only about a quarter smaller, because the signature and
the rest stay the same, and voices would sound worse. Sending nothing while somebody is silent
would save far more, and would tell the relay who speaks.

**Each device mixes what it hears.** It decodes every voice by itself, so it can also show who
is speaking. A muted member sends silence and says so.

**The relay has limits:** each client can send 16 KiB each second to the room of a group, instead
of the 160 of a call between two people. The other limits of ADR 0028 are the same.

**Companies cannot take part,** because they cannot be in groups.

## Alternatives

- **The relay mixes the voices:** each device would receive only one. But the relay would hear
  everybody.
- **A connection between each pair:** nothing new in the relay, and each device would send its
  voice once for each member.
- **A random key in the message:** simpler, but whoever is removed would still have it, and
  whoever is added would have to be told.
- **[SFrame](https://www.rfc-editor.org/rfc/rfc9605) with keys for each sender:** made for this.
  It does not stop members from speaking as each other without signatures, which it leaves to
  others. With them, it would be almost the same packets.

## Consequences

- **The relay sees how many IP addresses are in the same room,** when, and for how long. It
  learns that they belong to one group, though not which. It cannot tell who is speaking.
- **It costs the relay the square of the people:** with 10, each sends about 7 KiB each second
  and receives 9 times as much, and the relay sends about 600 KiB. A relay on a small line
  must consider it.
- **The voice is late by 20 ms more** than between two people.
- A member's phone decodes every voice. Only a few have been tried at once.
- Whoever holds the relay can replay what was said in the same call to those who have just
  entered. It can do nothing with what comes from other calls.
- Members who have an older app do not see the call, nor that it took place. Relays must be
  updated.
