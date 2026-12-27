# 0017: Limits for each client of a relay

Status: accepted for development

## Context

Anyone who knows a relay's address can use it, and nobody has an account. One person
could fill it, or keep it so busy that it stops answering the others.

## Decision

**A client is an IP address,** or a /64 network with IPv6, where one customer can choose
any address. The relay has nothing else to go by, and must not ask for more.

| For each address | At once | Comes back in |
|---|---|---|
| Requests and new connections | 600 | A minute |
| New queues | 500 | A day |
| Stored envelopes and slots, 256 bytes added to each | 32 MiB | A day |
| Stored parts of files ([ADR 0024](0024-files.md)) | 1 GiB | A day |
| Open connections | 512 | When they close |

What has been used comes back evenly, not at midnight. Envelopes last 30 days, so one
address can hold about a quarter of the database.

**Only what is really added counts.** Repeating a request whose answer was lost never
fails because of the limits on queues and envelopes, and reading and confirming do not
use them.

**Addresses stay in memory.** They are never written or logged, and are forgotten as
soon as the client has its whole budget back: a minute after its last request, or at
most a day after it stored something. Restarting the relay forgets them all.

**Over the limits,** the relay answers `429`, or closes a new connection before the
handshake, which is the expensive part. The app keeps the message and tries again.

**Shared addresses:** `--people-per-address N` multiplies every limit. Without it, a
relay behind Docker or a proxy may see everyone as one client.

## Alternatives

- **Accounts or invites to the relay:** precise, but the relay would know who each
  person is.
- **Anonymous tokens or proof of work:** no address needed. Much more to build and, for
  proof of work, battery to spend. Tokens remain the direction for public relays.
- **Limits by queue:** creating another queue would be enough to get around them. The
  existing limit for each queue (ADR 0012) stays.

## Consequences

- Someone with many addresses can still fill or slow down the relay. A public relay also
  needs protection from its network provider.
- **Mobile networks put many people behind one IPv4 address.** They share its limits, and
  one of them can use them up. A relay with many users must raise them.
- The relay already sees these addresses while clients are connected. Now it also
  remembers, for up to a day, how much each one stored: a copy of its memory would show it.
- The numbers are estimates and have not been tried with many users.
