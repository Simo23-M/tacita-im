# 0001: MLS through OpenMLS

Status: accepted

## Context

Tacita needs 1:1 chats, groups and several devices per person. We will not design
our own cryptographic protocol.

## Decision

Use MLS (RFC 9420) for every conversation, through OpenMLS. Start with
`MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519`, the suite RFC 9420 requires every
implementation to support. Store the suite with each conversation so it can be
migrated.

## Alternatives

- **libsignal:** proven, with better deniability, but its maintainers do not
  support use outside Signal.
- **Olm/Megolm (vodozemac):** made for Matrix; needs separate mechanisms for 1:1 and groups.
- **MLS++ (C++):** viable, but loses the memory safety that motivates ADR 0002.

## Consequences

- One protocol covers 1:1, groups and multi-device.
- Commits need a single order per group. See [commit ordering](../architecture.md#commit-ordering).
- Messages are signed, so deniability is weaker than in Signal.
- OpenMLS has had security fixes, including
  [GHSA-8x3w-qj7j-gqhf](https://github.com/advisories/GHSA-8x3w-qj7j-gqhf), fixed
  in 0.7.2. Dependencies must be checked against advisories in CI.
- Post-quantum MLS suites are still an IETF draft. Until we migrate, traffic
  recorded today could be decrypted by a future quantum computer. Decide before launch.
