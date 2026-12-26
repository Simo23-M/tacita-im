# 0008: First delivery protocol and invites

Status: accepted for development; to be reviewed before phase 2

## Decision

**Relay.** Plain HTTP requests on random 128-bit queue ids:

| Request | Who | Effect |
|---|---|---|
| `PUT /q/{queue}` | Owner | Creates the queue |
| `POST /q/{queue}/{envelope}` | Anyone with the address | Stores an opaque payload |
| `GET /q/{queue}?wait=20` | Owner | Returns the oldest envelope, waiting if there is none |
| `DELETE /q/{queue}/{envelope}` | Owner | Confirms it was processed |

The owner proves ownership with a separate random *read key*. Contacts know the
address, so without it they could read or delete each other's pending envelopes.

**Payload.** Sealed for the queue, see [ADR 0009](0009-sealed-envelopes.md).

**Invite.** `<queue address>#<queue key>.<identity>.<key package>`. It carries the key package,
so the relay never sees it. The person who joins sends the MLS welcome, then their
own destination *inside* an encrypted message, so that the relay cannot read it.

## Alternatives

- **Key packages stored on the relay:** shorter invites, but more for the relay to
  see and to abuse. Needed later for reusable invites.
- **WebSocket:** more efficient, but more to build. Can replace `GET` later.

## Consequences

- An invite works once. Anyone who intercepts it can use it first, so people must
  compare identity codes after connecting.
- An invite is about 800 characters. That fits in a QR code but not in one that is
  comfortable to scan; a more compact encoding is needed before the Android app.
- The person who sent the invite learns who joined only from the code they compare.

## Before anyone else uses it

- TLS. Today the network can see queue ids and read keys. Contents stay encrypted.
- Storage on disk for the relay, expiry of queues and envelopes, and limits per client.
- Forwarding between relays (ADR 0007). Until then the client refuses to contact
  any relay but its own.
