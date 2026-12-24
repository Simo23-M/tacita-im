# tacita-core

Protocol, storage and sync, with no user interface and no network code. This is
the first part of phase 1 in the [roadmap](../docs/roadmap.md).

The interfaces and tests are in place; the bodies marked `todo!()` are not. **Tests
fail until their step is implemented.** That is expected.

| Step | File | Goal | Rust to learn |
|---|---|---|---|
| 1 | `src/address.rs` | Create, print and parse queue addresses | `Result`, `?`, `&str` and `String`, traits |
| 2 | `src/delivery.rs` | Resend until confirmed, ignore repeats | Ownership, `&mut self`, collections, iterators |
| 3 | `src/device.rs` | Encrypted 1:1 conversations with OpenMLS | Library APIs, `let else`, `match`, error mapping |
| 4 | none | Everything together, through a fake relay | Nothing new: it checks steps 1 to 3 |

Work on one step at a time, from the repository root:

```bash
cargo test -p tacita-core --test step1_address
```

Then `step2_delivery`, `step3_device` and `step4_offline`. When a step is done,
remove the `#![allow(...)]` line at the top of its file and check:

```bash
cargo clippy -p tacita-core --all-targets
```

```bash
cargo fmt
```

## Rules

- Remote input must never cause a panic: no `unwrap`, `expect` or unchecked
  indexing on data that comes from outside.
- Errors and `Debug` output never contain contents, keys or queue ids.
- Do not write cryptography here. Use OpenMLS, and the operating system for randomness.

## Hints

- [The Rust Book](https://doc.rust-lang.org/book/): chapters 4 to 6 and 9 for
  step 1; 8 and 13 for step 2.
- [The OpenMLS Book](https://book.openmls.tech/) for step 3. Its examples may be
  older than 0.10, so prefer the [API documentation](https://docs.rs/openmls/0.10.0).
- In step 3, `MlsMessageIn::tls_deserialize_exact` separates malformed bytes from
  data that is well formed but wrong. `KeyPackageIn::validate` must be called
  before a received key package is used.

`src/invite.rs` is already complete. With steps 1 to 3 done, you can send the
[first message between two computers](../cli/README.md).

## Not covered yet

- Saving to disk, more than two devices and group changes.
- `join` does not check that a welcome describes a conversation of exactly two
  devices. This is needed before real use.
