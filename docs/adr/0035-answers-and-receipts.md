# 0035: Answers and receipts

Status: accepted for development

## Context

People want to answer one message among many, and to know whether what they wrote has
arrived. Both need a way to name a message that the two sides understand, which so far
did not exist. Whoever says that something has arrived also says when they were reachable.

## Decision

**A message is named by what it is.** Its id is the first 16 bytes of the SHA-256 of the
encrypted message as it travels. Everyone who has it can work the id out, and it adds
nothing to what is sent. It also exists for the messages of older versions. Those already
on a device before this version have none, and cannot be answered.

**An answer carries only the id.** Each device shows the quote from its own history. If the
message is not there, it says so. Nobody can put words in the mouth of someone else, and a
message that was deleted does not come back inside an answer.

**"Arrived", never "read".** A device says that a message has reached it. It does not say
that someone has looked at it, and the app does not offer it.

**Only between two people.** In a group each message would bring as many receipts as there
are members, and tell all of them when each one is reachable. Companies get none either:
they could follow when their customers are online.

**Together, and last.** Up to 100 receipts travel in one envelope, after everything else that
waits. Receipts have no receipts.

**They can be turned off,** in the profile. Whoever does still sees those of the others.
Taking them away as a punishment would not protect anybody.

**A ring that fills, not ticks.** A clock until the message leaves, an empty ring while only
the relay has it, a full dot when it is on the other device. Ticks have come to mean "read"
for many people. Where nobody will ever say, as in groups, there is no sign at all.

**What an old version does not know is not lost without a word.** The kinds of content are
divided: up to 63 those that can be ignored, such as receipts, and from 64 those that people
wrote. If one of the second does not know a kind, it says that a newer version is needed.

## Alternatives

- **A number chosen by the sender:** two messages could have the same one, by mistake or on
  purpose, and an answer would mean something else to each side.
- **The text of the quote inside the answer:** it would always be shown, but could be invented.
- **Receipts for what has been read:** useful to whoever waits, and a pressure on whoever reads.

## Consequences

- The relay sees that something leaves shortly after something arrives. It already saw when
  a device is reachable, and an answer looks the same as a receipt.
- The other person learns when this device was online, if it was off when they wrote.
- Both sides need this version. Towards an older one the ring stays empty, and answers do not
  appear at all: this is the first version that says when it does not know something.
