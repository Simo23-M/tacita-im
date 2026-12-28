# 0032: Problem reports

Status: accepted for development

## Context

Tacita collects nothing about how it is used or how it fails
([threat model](../threat-model.md), requirement 8). So whoever writes it learns of a problem
only if someone tells them, and those who do rarely know which version they have or what
went wrong inside.

## Decision

**The app prepares a text, and the person sends it.** They write what happened, read
everything else that would go with it, and can leave that out. One button opens a page of
GitHub with the report ready to be published, and another copies it. The app itself sends
nothing.

**The details are about the program, not the person:** the version, the model of the device
and its system, and the last 20 things that went wrong since the app started. They stay in
memory.

**Of an error it keeps the kind and the place in the code, never the words.** The words of an
error may contain part of a message, a name or an address.

**It can also be done when the chats do not open,** which is when it is most needed.

## Alternatives

- **A service that receives crashes:** more reports, and a list of who uses Tacita, on which
  device and when.
- **A server of our own:** the same list, in our hands.
- **By e-mail:** private, but it shows the address of whoever writes, and others cannot see
  what is already known.

## Consequences

- Reports on GitHub are public and need an account there. The app says so.
- GitHub sees the IP address of whoever opens the page, as any site does.
- There will be few reports, and some will lack what matters.
