# 0047: A time for edits, and telling of them

- Status: accepted
- Date: 2026-12-30

## Context

[Editing](0045-finding-and-keeping.md) had no time limit and nobody was told: a mark beside the time
was meant to be enough. But whoever has read a message does not read it again, so an
appointment could change days later and only a small word would say so, far above.

## Decision

**A message can be edited for 15 minutes** after it was written. That is enough to correct it, and short
enough that what was agreed stays. The menu no longer offers it afterwards, the text field says until when, and the
core refuses it even if it was begun in time. Deleting has no limit: it leaves a trace that nobody
can mistake for the message.

**Whoever had already read it is told.** Their device notes that the message has changed, and until
they come back to the chat:

- a notification says that a message was edited, but never what it says, as for new messages;
- the list of chats shows a pencil.

In the chat a notice says it and leads to the message, which keeps its mark for ever. Whoever had not read it is not
told: they will only read the new words, with the mark. A message edited again before they look does not
notify again, and a muted chat never does.

**Reading on one device is enough for all,** as for [new messages](0039-devices.md).

**An edit that arrives late is accepted.** The receiver knows when an edit arrives, not when it
was made: someone may have corrected a message at once and then been offline for a day. Were
each device to judge by its own clock, the members of a group would end up with different texts. A
time written in the edit would prove nothing, because the same app that ignores the limit would
write it. Against a modified app the defence is that it cannot edit unnoticed.

## Alternatives

- **Refusing late edits on arrival:** see above.
- **Keeping the old words:** they may be exactly what the author wanted to take back.
- **A message in the chat for each edit:** many edits would bury the conversation.

## Consequences

- A modified app can edit at any time, but those who had read the message are told all the same.
- The time counts from when the device shows that the message was written. Another device of the
  same person that was off then counts from when it received it.
- An app from before this version edits without a limit, and does not tell.
