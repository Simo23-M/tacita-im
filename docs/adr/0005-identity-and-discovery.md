# 0005: Keys as identity, optional discovery

Status: accepted; the discovery protocol is still open. With [0041](0041-users.md) the username
is no longer optional

## Decision

An identity is a key generated on the device. People connect by link or QR code.
A username and a phone number are both optional, independent and removable.

## Alternatives

- **Mandatory phone number:** less spam and automatic contacts, but no anonymity
  and an SMS cost for every user.
- **No directory at all:** the least metadata, but harder to adopt.

## Consequences

- The directory knows which numbers and usernames are registered.
- Hashing phone numbers does not protect them: the space is small enough to try
  every number. Discovery needs explicit consent, strict rate limits and a
  protocol that hides the address book from the server.
- Without mandatory numbers, spam needs another brake: first contact always
  requires an invitation or an accepted request.
- Losing every device means losing the identity unless a recovery key was saved.

## Open

The private lookup protocol, SMS provider and username rules are decided in phase 4.
