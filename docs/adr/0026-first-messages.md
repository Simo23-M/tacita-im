# 0026: Writing before the other person joins

Status: accepted for development

## Context

To write to someone new, a person had to create an invite, send it, and wait for the
other to use it. Only then could they say why. A message should be enough to begin.

## Decision

**A chat can be written in as soon as its invite exists.** The texts wait on the device
that wrote them. When the other person joins, they leave by themselves, in order. In both
histories they come before everything else, with the time at which they were written.

**The app shares the invite inside a sentence** that says what Tacita is and what to do.
Whoever receives it can paste the whole message: the app finds the invite in it, even if
another program has broken it into lines.

**Only texts wait.** Files need someone to be encrypted for.

A company cannot begin a chat this way, or it would write more than it may
([ADR 0023](0023-badges.md)).

## Alternatives

- **Putting the text in the invite:** it would arrive at once. But the invite travels
  through other apps, which could then read the text. It would also make the QR code too
  dense for a camera.
- **Leaving the text encrypted on the relay:** it would arrive even if the writer is
  offline. The key would have to travel with the invite, so whoever sees the invite and
  the relay could read it, and the relay would keep texts for people who never come.

## Consequences

- The text arrives when the writer's device is connected, not when the invite is used.
- Whoever takes the invite before the right person also receives the texts. The app keeps
  saying not to show it to anyone else.
- Tacita does not send the invite: another app does, and learns that it was sent.
