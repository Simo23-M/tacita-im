# 0004: Central service first, relay-ready

Status: accepted

## Context

Self-hosting reduces dependence on one operator. Running many relays from day one
means handling version skew, abuse and reliability before the app works.

## Decision

Launch with one service run by the project. Put the relay in every queue address
and keep delivery separate from the directory, so third-party relays can follow.

## Alternatives

- **Central only:** simpler, but dependence on one operator becomes permanent.
- **Federation with accounts:** replicates metadata across servers.
- **Peer-to-peer:** offline delivery and iOS are very hard.

## Consequences

- At launch there is a single point of trust, cost and blocking.
- Clients must never hard-code the relay host. Tests should run with two relays
  from phase 1, even though only one is public.
- Third-party relays cannot open until messages are forwarded between relays, so
  that a contact's relay never sees the sender's IP address. See
  [ADR 0007](0007-ip-addresses.md).
