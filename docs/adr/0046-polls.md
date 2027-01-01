# 0046: Polls

- Status: accepted
- Date: 2026-12-30

## Context

A group that has to choose a day or a place writes many messages to do it. A question with answers to
choose from does it in one. What matters is that everyone counts the same votes, and that nobody
believes a poll to be more secret than it is.

## Decision

**A poll is a message** with a question and 2 to 12 different answers, and says whether one or more can be
chosen. It is encrypted like the others, can be answered and deleted, and disappears if the chat's messages
do. The relay cannot tell it from a text.

**A vote is an [act](0043-acts.md)** that carries all that a person has chosen, not what has changed.
It has a version, as [edits](0045-finding-and-keeping.md) do: the highest counts on every device, in
whatever order they arrive. No choice at all takes the vote back.

**A person votes once,** with whichever of their devices. In a group the vote belongs to the identity that MLS
has verified, so nobody can vote for someone else.

**Everyone sees who chose what,** and the app says so to whoever writes the question. Each device counts by
itself, so it has to know whose each vote is. Hiding the names on the screen only would be
a false promise.

**The question cannot be edited or forwarded.** Whoever has voted has answered it as it was, and elsewhere it
would arrive without its votes: it can be asked again.

## Alternatives

- **Secret votes:** they need cryptography made for elections, and in a group of ten people the
  result alone says a lot. Promising less is more honest.
- **Letting whoever asks count the votes:** they could lie, and nothing would work while they are
  offline.
- **Closing a poll:** devices would have to agree on which votes came first. It can come later as
  another act.

## Consequences

- Whoever joins a group later does not see its polls, as with every message.
- The vote of someone who has left stays.
- An older app says that it has received something of a newer version.
