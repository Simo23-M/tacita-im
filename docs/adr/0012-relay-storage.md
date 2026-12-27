# 0012: What the relay keeps, and for how long

Status: accepted for development

## Context

A device deletes its copy of an envelope once the relay accepts it. A relay that
forgets on restart therefore loses messages. A relay that remembers everything
becomes an archive of who was active and when.

## Decision

**SQLite on disk.** The relay answers "accepted" only after the envelope has reached
the disk (`synchronous=FULL`), and deletes it when the recipient confirms it. Deleted
data is overwritten (`secure_delete`).

**Only what it needs.** For each queue: its id, a SHA-256 of the read key, the last
day on which its owner asked for envelopes. For each envelope: id, queue, day of
arrival, sealed payload. For each slot ([ADR 0022](0022-groups.md)): id, day, sealed
payload, deleted after 30 days. No IP addresses, no senders, no times more precise than a day.

**Nothing stays forever.** The owner can delete a queue at any time
([ADR 0016](0016-deleting-chats.md)). An envelope that nobody collects is deleted after 30 days.
A queue whose owner does not return is deleted after 90. Writing to a queue does not
keep it alive. A client that finds its queue missing creates it again.

**Limits.** 1024 envelopes for each queue and 4 GiB for the whole database. Beyond
them the relay refuses, and the sender keeps the message and tries again.

**Files are elsewhere,** in a database with its own space and the same rules
([ADR 0024](0024-files.md)). For each part: id, a SHA-256 of the key that erases it, day,
sealed payload.

## Alternatives

- **Encrypting the relay's database:** the key would sit on the same machine.
  Envelopes are already sealed, and read keys are stored only as hashes.
- **Exact times:** useful for debugging, but a stolen copy would show habits.
- **Postgres:** one more service to run. Worth it only with several relay servers.

## Consequences

- Someone who takes the disk learns how many queues exist, how many envelopes wait in
  each, and on which day an owner was last seen. They cannot read messages, collect
  envelopes or tell who the owners are.
- **A message not collected within 30 days is lost without warning the sender.** The
  app should say so.
- Overwriting does not guarantee deletion on flash storage, or in backups of the
  server.
- One client can use only a part of this: see [ADR 0017](0017-relay-limits.md).
