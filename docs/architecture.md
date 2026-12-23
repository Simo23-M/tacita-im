# Architecture

Status: draft. Nothing here is implemented yet.

```mermaid
flowchart LR
  subgraph device[User device]
    ui[Flutter UI] --> core[Rust core]
    core --> db[(Encrypted database)]
  end
  core -->|encrypted envelopes| delivery[Delivery service]
  core -->|encrypted blobs| blobs[Attachment store]
  core -.->|opt-in| directory[Directory]
  delivery -.->|content-free wake-up| push[APNs / FCM]
```

## Components

**Rust core.** MLS state, storage, sync and all parsing of remote data. The UI
never sees keys and never parses network input.

**Flutter UI.** Shows state and sends commands. No protocol logic.

**Delivery service.** Store-and-forward queues with random addresses. Deletes an
envelope once the recipient confirms it, or when it expires. Has no accounts and
does not link MLS.

**Attachment store.** Holds blobs encrypted on the device with a random key; the
key travels inside the MLS message. Blobs expire.

**Directory.** A separate service with a separate database, used only by people
who choose a username or phone number.

## Addresses

A queue address always includes its relay, for example
`tacita://relay.example/q/<random>`. At launch there is one relay. Clients must
still treat the host as data, so third-party relays can be opened later without
a protocol change.

## Conversations and devices

Each *device* is an MLS member; an account is a set of devices. A 1:1 chat is a
group containing the devices of two people. Adding a device changes every group
its owner belongs to and is shown to contacts.

### Commit ordering

MLS changes membership and keys through *commits*, and each epoch accepts exactly
one. Independent queues do not provide that order, so each group needs one
agreed place to order its commits.

The candidate design is a per-group *ordering log* on one relay: it accepts the
first commit for an epoch and rejects the rest, without seeing contents. The cost
is that this relay learns how active that group is. This must be settled by a
separate ADR before groups or multi-device are built.

## A message, end to end

1. The core encrypts the message with MLS and pads it.
2. It writes the envelope to a local outbox, so a crash or lost connection loses nothing.
3. It sends the envelope to the queues of the recipient devices.
4. The relay stores it and, if needed, sends a content-free push.
5. The recipient fetches, decrypts, stores, and only then confirms.
6. The relay deletes the envelope.

Delivery is at least once, so the core must discard duplicates.

## Transports

Internet and, later, Bluetooth implement the same interface: carry opaque
envelopes. Messages can be written offline; commits wait until the ordering log
is reachable.

## Planned layout

```text
core/      Rust: protocol, storage, sync
server/    Rust: delivery, attachments, directory
app/       Flutter
docs/      Design documents and decisions
spikes/    Throwaway experiments, never shipped
```
