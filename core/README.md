# tacita-core

Protocol, storage and sync, with no user interface and no network code.

| File | Responsibility |
|---|---|
| `src/client.rs` | **Start here.** What apps use: one method, and one transaction, per action |
| `src/store.rs`, `src/schema.sql` | The encrypted database |
| `src/address.rs` | Queue addresses: create, print, parse |
| `src/mailbox.rs` | Seals and pads envelopes, so that the relay sees only the address |
| `src/delivery.rs` | Resend until confirmed, ignore repeats |
| `src/device.rs` | Encrypted 1:1 conversations. The only file that uses MLS |
| `src/content.rs` | What a decrypted message means |
| `src/media.rs` | What a file is, and its encrypted parts |
| `src/invite.rs` | The text or QR code that starts a conversation |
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
- What belongs together is saved in one transaction. Nothing leaves the device before
  the transaction that produced it ([ADR 0010](../docs/adr/0010-local-storage.md)).
- A new `Error` that is the fault of an incoming envelope must be listed in
  `blames_the_envelope`. When in doubt leave it out: a wrong entry loses messages.

## Where to extend it

| To add | Change |
|---|---|
| A kind of message (receipt, reaction) | A variant and a number in `content.rs`, and what to do with it in `process` in `client.rs`. Older clients answer `Unsupported` |
| Something to remember | A new SQL file, added at the end of `MIGRATIONS` in `store.rs`. Never edit a released one |
| An action for the app | A method in `client.rs` that does all its work in one transaction |
| A kind of file | `Kind` and `Format` in `media.rs`, only at the end of their lists, and how to show it in the app |
| Another badge | What the device can check by itself in `client/trust.rs` or `client/company.rs`, and a field in `Chat` |
| Several devices | `MEMBERS` and the handling of commits in `device.rs`, after deciding on [commit ordering](../docs/architecture.md#commit-ordering) |
| Another ciphersuite | `CIPHERSUITE` in `device.rs`, `KEY_LEN` and `VERSION` in `mailbox.rs`, plus a migration |
| Another transport (Bluetooth) | Nothing here: a transport carries `Envelope`s |

## Limits today

- The database cannot be backed up by copying the file: an old copy would bring back
  used keys.
- A lost or stolen key cannot be revoked: whoever has a copy of the database and of its
  key is that device. Renewing keys ([ADR 0018](../docs/adr/0018-renewing-keys.md)) only
  shuts out someone who listened.
- Up to five messages may arrive out of order (the OpenMLS default); older ones
  are lost.
- With a single relay, IP addresses and timing can still link the two queues of a
  conversation ([ADR 0009](../docs/adr/0009-sealed-envelopes.md)).
