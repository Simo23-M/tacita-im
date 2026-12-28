# First message between two Linux computers

> Development tools: nothing has been audited.

Building needs a C compiler, CMake, `make` and Perl. On Debian and Ubuntu:

```bash
sudo apt install build-essential cmake perl
```

Check first that the tests pass:

```bash
cargo test --workspace
```

## On computer A

Start the relay and leave it running:

```bash
cargo run -p tacita-relay -- --listen 0.0.0.0:8080
```

It prints its address: a long key, `@`, and where it is. The key proves that nobody
else is answering in its place. It is saved, so the address stays the same next time.

In a second terminal, create an invite with that address:

```bash
cargo run -p tacita-cli -- invite --relay ADDRESS
```

The first time it asks you to choose a passphrase, which protects the messages on
that computer. It cannot be recovered.

A phone with the [app](../app/README.md) can scan the code printed below the invite,
instead of the next step.

## On computer B

Copy the relay's address and the whole invite to B. Use the same address, and paste
the invite when asked:

```bash
cargo run -p tacita-cli -- join --relay ADDRESS
```

Both screens show two codes: *you* on one must match *them* on the other. Then write
a message and press Enter. Ctrl+D quits. A can write before B is there: the messages leave
as soon as B joins.

## Continuing later

On either computer, with the relay running:

```bash
cargo run -p tacita-cli -- open
```

The latest messages appear again, and anything not sent yet leaves now. Data is in
`~/.local/share/tacita`. Each folder holds one conversation: to start another one,
or to try both sides on the same computer, choose a different folder:

```bash
cargo run -p tacita-cli -- --data /tmp/tacita-b join --relay ADDRESS
```

## Space for photos and videos

The relay keeps at most 16 GiB of files from the app, in its folder. To change it, in GiB:

```bash
cargo run -p tacita-relay -- --listen 0.0.0.0:8080 --file-space 4
```

## Deleting

```bash
cargo run -p tacita-cli -- delete
```

The messages disappear from this computer. The other side keeps its copy and is told.
The folder can then be used for a new conversation.

## If it does not work

- **`cannot reach the relay` on B:** check that the part after `@` is A's address on
  your network: `hostname -I` on A shows it. If it is not, replace only that part, in
  both commands. If it is, A's firewall is probably blocking port 8080.
- **`does not have the key`:** something else is answering at that address, or the
  relay lost its key file. Copy the address again from the relay's screen.
- **`predates encrypted connections`:** the folder holds a conversation from an older
  version. Start a new one with `--data`.
- **`different relay`:** `--relay` is not written the same way on A and B.
- **B is ready but A does not react:** the invite was already used. Create another,
  in a new folder on both computers.
- **`already open in another program`:** close the other `tacita` using that folder.
