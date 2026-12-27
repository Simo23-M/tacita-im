# 0020: Names

Status: accepted for development

## Context

There are no accounts, so nobody has a name that the relay knows. At first the app asked
only what to call the other person. In the first trial between two devices, both people
wrote their own name there, and each saw their own name above the chat.

## Decision

**Each person writes their own name,** and it reaches the other side encrypted, as soon as
the two devices are connected. The relay sees only one more envelope, like the others.

**A name belongs to one chat.** The app proposes the last one used, but a different one,
or none, can be given to each person.

**A name chosen by the reader wins.** It never leaves the device. Without it, the app shows
the name that the other person gives.

**Names are cleaned before showing them:** at most 60 characters, without control
characters or those that change the direction of the text.

## Alternatives

- **Only better words around the old field:** each person would still have to name the
  other before knowing who accepted the invite.
- **The name inside the invite:** whoever intercepts the invite would read it, and the QR
  code would grow.

## Consequences

- **A name proves nothing.** Anyone can call themselves anything, and change it later. Only
  the two codes prove who is on the other side.
- A version that does not know names ignores them.
- Chats started earlier have no name until each person writes theirs in the details.
