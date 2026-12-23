# 0007: Never share device IP addresses

Status: accepted

## Context

An IP address reveals approximate location and helps link activity to a person. A
relay must see the address of a device that connects to it directly. Nobody else
needs to.

With one relay, contacts never see it. With third-party relays, a malicious contact
could run a relay and learn the IP address of everyone who writes to them.

## Decision

Tacita never shares a device's IP address with contacts, group members, the
directory or other relays.

1. A device connects only to its own relay.
2. Messages for other relays are forwarded, with the destination queue encrypted
   for the recipient's relay. The protocol supports this from phase 1, and it is
   mandatory before third-party relays open.
3. Relays never write IP addresses to disk or pass them on.
4. The app supports a SOCKS5 proxy, for people who also want to hide their address
   from their own relay.

## Alternatives

- **Tor for everyone:** also hides the address from the relay, but adds latency and
  battery use, is blocked on some networks, and is fragile in the background on iOS.
- **Direct connections to every relay:** simpler, but exposes senders to relays
  chosen by their contacts.

## Consequences

- Direct connections keep latency, battery use and complexity low, and allow rate
  limits by IP address without storing them.
- Forwarding adds a hop, and work for the sender's relay.
- It does not help if both relays are run by, or cooperate with, the same party.
  At launch there is only one relay, so it sees both ends.
- Calls, attachments and link previews must follow the same rule.
- Relays run by others may break rule 3. The app must make clear that choosing a
  relay means trusting it with your IP address.
