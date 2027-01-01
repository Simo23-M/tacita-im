# 0038: Photos to open once

Status: accepted for development

## Context

People want to send a photo that does not stay on the other phone. No app can guarantee it:
a changed app can keep the photo, and another camera can film the screen. A promise that
cannot be kept would be worse than none.

## Decision

**Whoever sends it chooses:** always, or once, for 3 seconds, for 10, or until it is closed.
Only for photos.

**It is deleted before it is seen.** The device deletes the file in the same transaction that
reads it, and only then draws the photo, from memory. If the app stops at that moment the
photo is lost, not seen twice.

**The sender keeps no copy.** It is deleted as soon as it has left. Otherwise "once" would be
true only for one of the two.

**Nothing shows what is in it.** There is no preview and no caption, neither in the chat nor
in an answer. In the core a photo with either is refused.

**It closes by itself** at the end of its time, and also when the app leaves the screen. On
Android the window is kept out of screenshots, recordings and the list of open apps while the
photo is there. Linux and browsers do not allow it.

**The app says what it cannot do,** in the place where the choice is made.

**Nobody is told that it was opened.** It would be a receipt for reading
([ADR 0035](0035-answers-and-receipts.md)).

## Consequences

- Whoever wants to keep the photo can. This is for people who agree, not against them.
- The encrypted parts stay on the relay until they expire, as those of every file. The key
  to open them is deleted from both devices.
- A photo opened in a [browser](0033-browser.md) passes through the phone, which forgets it
  first.
- In older versions they do not appear at all, as answers do not.
