# 0009: Sealed envelopes

Status: accepted for development; the external audit must cover it

## Context

MLS leaves a group id readable in every message, and both directions of a
conversation use the same one. A relay could therefore link the two queues. It could
also tell a welcome from a text, and estimate lengths.

## Decision

Encrypt each MLS message once more for the queue it goes to, with HPKE (RFC 9180) in
base mode and the same algorithms as our MLS ciphersuite.

- Each mailbox has its own random queue id and its own key pair. Contacts receive
  both as a *destination*, in the invite or inside an encrypted message.
- Before sealing, the message is padded to a multiple of 1024 bytes. A welcome and a
  short text have the same size. This replaces MLS padding.
- The full queue address is authenticated, so an envelope is valid for one queue only.
- The first byte is a format version.
- `Outbox` seals what it is given, so nothing can be queued unsealed.

The client also uses separate connections for its own queue and for writing to
contacts. Otherwise the connection itself would link the queues.

## Alternatives

- **Removing the group id from the MLS message:** depends on OpenMLS internals and
  leaves the kind of message and the epoch visible.
- **A key shared inside the conversation:** cannot protect the welcome, and needs its
  own key updates.
- **Relying on TLS:** protects from the network, not from the relay.

## Consequences

- Each envelope grows to at least 1073 bytes. Attachments must not travel this way.
- Whoever steals a mailbox key can remove this layer from recorded envelopes. They
  can then link queues, but not read contents, which MLS protects separately.
- The seal does not identify the sender. Anyone who knows a destination can write to
  it, and MLS rejects what is not genuine.
- HPKE here is not post-quantum. It must be migrated together with MLS.

## What the relay can still see

- Both queues are used from the same IP address, and at related times. With a
  single relay this can still reveal the link, especially when few people use it.
  Forwarding between relays ([ADR 0007](0007-ip-addresses.md)) or Tor makes it harder.
- When envelopes are sent and collected, and roughly how long they are above 1 KB.
