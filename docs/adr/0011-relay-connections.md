# 0011: Encrypted connections and relay identity

Status: accepted for development; the external audit must cover it

## Context

Contents are sealed on the device, but the network could see queue ids and read keys.
With a read key anyone can delete waiting envelopes. TLS solves this only if the
client knows that it is talking to the right relay.

## Decision

**The relay's key is part of its address:** `<Ed25519 public key>@<host>:<port>`, and
so also part of every queue address and invite. The client accepts that key and no
other, whatever the name or the date.

**No certificates.** TLS carries the bare public key (RFC 7250), so there is nothing to
issue, renew or parse.

**TLS 1.3 only, through rustls.** The key exchange is X25519MLKEM768, which combines a
classic and a post-quantum algorithm: recorded traffic stays protected even if one of
them is broken. The relay's signature is Ed25519, which a future quantum computer
could forge, but only for connections made from then on.

**Nothing that recognises a client.** Session resumption is off on both sides, because
it would let the relay link separate connections. The host name is not sent (no SNI).

**No fallback.** There is no option to disable encryption or verification.

## Alternatives

- **Certificates from public authorities:** need a domain, so they do not work on a
  home network. Any authority could be made to issue one for our relay.
- **Trust on first use:** the first connection can be intercepted unnoticed.
- **Pinning a certificate:** same guarantee, with X.509 to generate and parse.

## Consequences

- The address is longer: people copy it, they do not type it.
- **The relay's key cannot be replaced.** Losing it makes every address useless, and
  whoever steals it can impersonate the relay. Before a public relay exists, addresses
  should name an offline key that authorises the online one.
- A web client cannot check bare keys. Its relay will also need a certificate from a
  public authority.
- TLS must end at the relay itself, not at a proxy or CDN in front of it.
- The TLS extension for bare keys is rare, so an observer can recognise Tacita
  traffic. They could already do so from the relay's IP address.
- TLS does not hide sizes and times: an observer can still guess when an envelope is
  sent or received.
- The relay does not yet limit connections. This belongs with its other limits.
- Conversations created before this decision cannot continue.
