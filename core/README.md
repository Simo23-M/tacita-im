# tacita-core

Protocol, storage and sync, with no user interface and no network code.

| File | Responsibility |
|---|---|
| `src/address.rs` | Queue addresses: create, print, parse |
| `src/mailbox.rs` | Seals and pads envelopes, so that the relay sees only the address |
| `src/delivery.rs` | Resend until confirmed, ignore repeats |
| `src/device.rs` | Encrypted 1:1 conversations. The only file that uses MLS |
| `src/content.rs` | What a decrypted message means |
| `src/invite.rs` | The link or QR code that starts a conversation |
| `src/error.rs` | The errors everything above returns |
| `src/random.rs`, `src/hex.rs` | Small shared helpers |

```bash
cargo test -p tacita-core
```

## Rules

- Remote input must never cause a panic: no `unwrap`, `expect` or unchecked
  indexing on data that comes from outside.
- Errors and `Debug` output never contain contents, keys or queue ids.
- Do not write cryptography here. Use OpenMLS, and the operating system for randomness.
- Each safeguard has a test that fails without it.

## Where to extend it

| To add | Change |
|---|---|
| A kind of message (photo, receipt) | A variant and a number in `content.rs`. Older clients answer `Unsupported` |
| Storage on disk | The `Provider` type in `device.rs`; load the groups when a device opens; save `Outbox` and `Inbox` |
| Several devices, groups | `MEMBERS` and the handling of commits in `device.rs`, after deciding on [commit ordering](../docs/architecture.md#commit-ordering) |
| Another ciphersuite | `CIPHERSUITE` in `device.rs`, `KEY_LEN` and `VERSION` in `mailbox.rs`, plus a migration |
| Another transport (Bluetooth) | Nothing here: a transport carries `Envelope`s |

## Limits today

- Everything is in memory and is lost when the program ends.
- A lost or stolen key cannot be replaced yet: devices do not update their keys, so
  there is no recovery after a compromise. Past messages stay protected.
- Up to five messages may arrive out of order (the OpenMLS default); older ones
  are lost.
- With a single relay, IP addresses and timing can still link the two queues of a
  conversation ([ADR 0009](../docs/adr/0009-sealed-envelopes.md)).
