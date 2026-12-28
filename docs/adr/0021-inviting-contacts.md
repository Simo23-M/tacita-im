# 0021: Inviting from the phone's contacts

Status: accepted for development

## Context

People think of whom to write to by looking at their contacts. Other messengers ask for
all of them and send them to a server, which learns who knows whom.

## Decision

**Android shows its own list, and gives Tacita the one person chosen.** No permission is
asked, and the other contacts never reach the app.

**Only the name is taken,** as the private name of the new chat. It stays on the device. The
number is not read: the invite leaves through the app that the person picks to share it.

**On Linux the button is missing.** There is no list that every desktop has.

## Alternatives

- **Reading every contact:** it would allow a list inside Tacita, for a permission that
  many rightly refuse. It becomes useful only with the opt-in directory
  ([ADR 0005](0005-identity-and-discovery.md)).
- **Sending the invite by SMS to the contact's number:** the operator reads SMS, and could
  use the invite first. Whoever wants to can still choose the SMS app.

## Consequences

- Tacita does not know which contacts already use it.
- A contact renamed on the phone keeps its old name in Tacita.
