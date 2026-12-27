# 0010: Encrypted local storage

Status: accepted for development; the external audit must cover it

## Context

A device must remember its keys, conversations, history and unsent envelopes. Two
mistakes would be serious:

- **Losing step with MLS.** Every message uses a key once. If the disk goes back to
  an older state after a message has left, the next one uses the same key again. If
  a received message is confirmed to the relay but not saved, it is lost for good.
- **Leaving data readable** for someone who takes the computer or the phone.

## Decision

One SQLite database per device, encrypted as a whole with SQLCipher. OpenMLS keeps
its state there through its own `openmls_sqlite_storage`.

**One action, one transaction.** `client.rs` offers one method per action, and each
saves everything or nothing: for example "decrypt, advance the keys, add to the
history, remember the envelope id". The database is the only state. Groups are read
again for every action, so memory and disk cannot disagree.

**Disk first, network after.** Commits wait for the disk (`synchronous=FULL`). An
envelope is sent only after its transaction, and confirmed to the relay only after
it is saved.

**Whose fault it is.** An invalid envelope is refused and confirmed, or it would
block the queue forever. A problem of this device, such as a full disk, leaves the
envelope on the relay. `Client::receive` keeps the two apart in its return type.

**The key.** Phones will use a random key kept by the system. Where there is none, a
passphrase: SQLCipher derives the key with PBKDF2-HMAC-SHA512, 256,000 rounds.

**Deleted keys.** `secure_delete` overwrites deleted rows, so that used keys do not
stay in the file. Flash storage may still keep old copies of a block, encrypted.

## Alternatives

- **Encrypting single fields in plain SQLite:** leaves sizes, times and structure
  visible, and we would have to design it.
- **Our own file format:** we would have to write crash safety ourselves.
- **Argon2 for the passphrase:** resists guessing better. Needs a separate file for
  its parameters. To be decided before desktop apps are released.
- **Keeping groups in memory and saving changes:** faster, but a failed save would
  leave memory ahead of the disk.

## Consequences

- SQLCipher and OpenSSL are compiled in. Building needs a C compiler, `make` and
  Perl, and the first build takes longer.
- Only one program can open the database at a time.
- **Restoring an old copy of the file is dangerous:** it brings back used keys. Any
  future backup must export the history, never the MLS state.
- A forgotten passphrase cannot be recovered.
- The web version needs another storage, because SQLCipher does not run there.
