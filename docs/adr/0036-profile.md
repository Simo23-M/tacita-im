# 0036: The profile

Status: accepted for development

## Context

So far a name was chosen in every chat ([ADR 0020](0020-names.md)). People expect to choose
one name and a picture. A profile on a server would tell its owner, and whoever asks, who
exists and what they look like.

## Decision

**The profile lives on the device.** The relay does not know that it exists. The name and the
picture reach the other side inside the chat, encrypted like a message.

**A name for each chat is still possible.** The profile proposes one. Changing it also
changes the chats where that same name was in use, and no others: whoever is "Ann" for her
friends and "A. Rossi" for her landlord stays so.

**The picture follows the name.** It is shown only in the chats that use the name of the
profile, and only if there is a name. Otherwise the same face would link two names that
someone keeps apart. The app explains it if there is a picture without a name.

**Not in groups, for now.** There it would reach strangers, and each one who enters later.

**Small and clean.** A square of 256 pixels, a JPEG of at most 24 KiB in one message. It is
drawn again from its pixels, so place, date and device do not leave
([ADR 0024](0024-files.md)). What arrives is checked in the same way before it is shown.

**The profile is shared with the public id** ([ADR 0027](0027-public-ids.md)), as a code to
scan or as text. It lets someone write, and says neither the name nor the picture.

## Consequences

- Whoever receives a picture can keep it. Removing it asks their app to forget it.
- After a change, a device that was off for more than 30 days keeps the old name and picture
  until the next one.
- The same account on more devices is another matter, and is still to be designed.
