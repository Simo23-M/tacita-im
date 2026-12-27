# 0018: Renewing keys

Status: accepted for development

## Context

Each message has its own key, deleted after use, so stolen keys do not open past
messages. They did open every *future* one. MLS solves this with commits, which replace
a member's keys. Only one commit can be accepted in each epoch, and two devices that
write to separate queues have nobody to put theirs in order.

## Decision

**The two sides take turns.** The number of the epoch says who may renew: first the one
who sent the invite, then the other, and so on. Two renewals can never compete, and nobody
has to put them in order.

**A device renews when it writes and it is its turn,** so keys change every time an
answer goes back. After a theft, the thief loses access once the owner has renewed.

**The renewal travels with the message,** and with every one after it until an answer
shows that it has arrived. An envelope that expires or gets lost never separates the two
sides.

**A renewal may only change keys.** One that adds a member, replaces the identity or
arrives out of turn is refused, together with its message.

**Old keys are kept for one epoch,** for messages that were already on their way.

**Devices say that they can do this** in the signed capabilities of MLS. With an older
version, or in a chat started before this one, nothing changes.

## Alternatives

- **An ordering log on the relay:** needed for groups and multi-device
  ([architecture](../architecture.md#commit-ordering)), but the relay would learn which
  queues belong together. Two devices do not need it.
- **Either side renews, and one of two competing commits wins:** the loser must go back
  and encrypt again messages that may already have been read.
- **A renewal every few days:** traffic while nobody writes, and a longer wait after a
  theft.

## Consequences

- **Whoever only reads does not renew.** After a theft, that person is safe again only by
  writing, and it may take two answers if it was not their turn.
- It protects from someone who copies the keys and listens. Whoever steals them and *acts*
  first, with the device's identity, can take its place: people must then start a new chat.
- A renewal adds about 500 bytes. A text of up to about 360 still fits the smallest
  envelope, so it does not show. A longer one may take one block more.
- Chats started earlier must be started again to have this.
- Groups and multi-device will need another way to put commits in order.
