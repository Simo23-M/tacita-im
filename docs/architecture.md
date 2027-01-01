# Architecture

Status: draft. So far there are 1:1 conversations in the [core](../core/README.md),
a relay, a [command-line client](../cli/README.md) and an
[app](../app/README.md).

```mermaid
flowchart LR
  subgraph device[User device]
    ui[Flutter UI] --> core[Rust core]
    core --> db[(Encrypted database)]
  end
  core -->|encrypted envelopes| delivery[Delivery service]
  delivery -->|encrypted blobs| blobs[Attachment store]
  delivery -.->|opt-in lookups| directory[Directory]
  delivery -.->|content-free wake-up| push[Apple push, iOS only]
```

## Components

**Rust core.** MLS state, storage, sync and all parsing of remote data. The UI
never sees keys and never parses network input.

**Flutter UI.** Shows state and sends commands. No protocol logic.

**Delivery service.** Store-and-forward queues with random addresses. Deletes an
envelope once the recipient confirms it, or when it expires. No queue belongs to an
account, and it does not link MLS.

**Attachment store.** Part of the relay, with its own database. Holds files in parts
encrypted on the device; the key travels inside the MLS message. Parts are erased once
collected, or expire ([ADR 0024](adr/0024-files.md)).

**Rooms.** Part of the relay too, in memory only. Two connections meet in each, or those of
a group, and it passes the packets of a call between them ([ADR 0028](adr/0028-calls.md),
[ADR 0031](adr/0031-group-calls.md)). In a group each camera has one of its own, where only
those who watch it go ([ADR 0034](adr/0034-group-video.md)).

**The page.** The same Flutter screens compiled for browsers, without the core. It asks a
phone or a computer for everything it shows, through a room of the relay and with keys that
come from a QR code ([ADR 0033](adr/0033-browser.md)).

**Users.** On the global relay only: a table of numbers derived from the nicknames, each with
a record that it cannot read ([ADR 0041](adr/0041-users.md)).

**Directory.** Not built: a separate service with a separate database, used only by people
who choose to be found by phone number.

## Addresses

A queue address always includes its relay, for example
`tacita://<relay key>@relay.example/q/<random>`. The client talks only to a server
that has that key ([ADR 0011](adr/0011-relay-connections.md)). At launch there is one
relay. Clients must still treat the address as data, so third-party relays can be
opened later without a protocol change.

## IP addresses and forwarding

A device connects only to its own relay, and its IP address goes no further. To
reach a queue on another relay, the message is forwarded:

```mermaid
flowchart LR
  a[Sender device] -->|sees sender IP| r1[Sender's relay]
  r1 -->|sees only the first relay| r2[Recipient's relay]
  r2 --> b[Recipient device]
```

The destination queue is encrypted for the recipient's relay, so the sender's
relay knows which relay a message goes to, but not which queue. Neither side sees
both ends unless the two relays cooperate or are the same.

At launch there is one relay, so it sees both the sender's IP address and the
queue. The protocol includes forwarding from the start, and tests cover it with
two relays. See [ADR 0007](adr/0007-ip-addresses.md).

The same rule applies to attachments: a device fetches them through its own relay,
never directly from a host chosen by a contact. The directory is also reached
through the relay.

## Conversations and devices

Each *device* is an MLS member; a person is a set of devices, and the first signs for the
others. A 1:1 chat is a group containing the devices of two people. Adding a device changes
every group its owner belongs to and is shown to contacts. The devices of a person also have
a group of their own, where they keep each other up to date
([ADR 0039](adr/0039-devices.md)).

### Commit ordering

MLS changes membership and keys through *commits*, and each epoch accepts exactly
one. Independent queues do not provide that order, so each group needs one
agreed place to order its commits.

Two devices do not need one: they take turns ([ADR 0018](adr/0018-renewing-keys.md)).
A group uses *slots* on its relay: small boxes that only the first to come can fill. The
members derive the address of the next slot from the current epoch's secrets, so the
relay cannot tell that two slots belong to the same group
([ADR 0022](adr/0022-groups.md)).

## Who is on the other side

The core tells the UI what it has checked, never what it was told. A person is verified
once their code has been compared. A company proves its web domain with the DNS
signatures, which its device sends in the chat, so nobody has to be asked. The core also
enforces what a company may do ([ADR 0023](adr/0023-badges.md)).

## Reaching someone new

A chat needs a key package from one side. It travels in an *invite*, which works once.
The relay never sees it. Texts written before the
invite is used wait on the device ([ADR 0026](adr/0026-first-messages.md)). A *public id*
is an address without a key package. Whoever has it sends a sealed request with an invite
inside, and a chat starts only if it is accepted ([ADR 0027](adr/0027-public-ids.md)). A
*nickname* leads to a public id. A relay keeps them under numbers derived from them
([ADR 0040](adr/0040-nicknames.md)). One relay is the *global* one: everyone takes a nickname
there before anything else, which makes them a *user*, and there they are looked for
([ADR 0041](adr/0041-users.md)).

## A message, end to end

1. The core encrypts the message with MLS, then pads it and seals it for the
   recipient's queue ([ADR 0009](adr/0009-sealed-envelopes.md)).
2. It saves the envelope, the history and the new key state together
   ([ADR 0010](adr/0010-local-storage.md)), so a crash or lost connection loses nothing.
3. It sends the envelope to its own relay, addressed to the queues of the recipient
   devices. If a queue is on another relay, the first relay forwards it.
4. The recipient's relay stores it until the device, which stays connected, takes it.
   Android uses no push service ([ADR 0015](adr/0015-notifications.md)). iOS will need
   a content-free push.
5. The recipient fetches, opens the seal, decrypts, stores, and only then confirms.
6. The relay deletes the envelope.

Delivery is at least once, so the core must discard duplicates.

What is done later with a message, such as deleting it, [editing](adr/0045-finding-and-keeping.md) it
or [voting](adr/0046-polls.md), travels in the same way: an *act* that
names it, and that each device checks before obeying ([ADR 0043](adr/0043-acts.md)). Facts about a message, such as how long it lasts, travel around
its content ([ADR 0044](adr/0044-disappearing-and-locking.md)).

## A call

1. The caller enters a new room on the relay, then sends its address and a key in the chat.
2. The other device enters the same room, sees that the caller is there, and rings.
3. Once answered, both send a packet every 20 ms, encrypted with that key. The system's side
   of the app opens the microphone and the speaker, and `voice/` does the rest.
4. Either side can turn on its camera. The system's side encodes the pictures and draws those
   that arrive, and `net/` decides how many can go without delaying the voice.
5. The last packet says that it is over, and the chat remembers how it went.

In a group there is no caller: whoever wants enters the room, with a key that comes from the
group itself.

See [ADR 0028](adr/0028-calls.md), [ADR 0029](adr/0029-video-calls.md),
[ADR 0031](adr/0031-group-calls.md) and [ADR 0034](adr/0034-group-video.md).

## Transports

Internet and, later, Bluetooth implement the same interface: carry opaque
envelopes. Messages can be written offline. In groups, changes to the members
or to the rules wait until the relay is reachable.

## Planned layout

```text
core/      Rust: protocol, storage, sync
media/     Rust: prepares voices and videos, prepares and reads pictures
net/       Rust: connections to relays
qr/        Rust: draws and reads QR codes
server/    Rust: delivery, attachments, rooms for calls, directory
voice/     Rust: the sound of calls
cli/       Rust: command-line client for development
app/       Flutter: Android and Linux
docs/      Design documents and decisions
spikes/    Throwaway experiments, never shipped
```
