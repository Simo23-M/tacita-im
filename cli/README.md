# First message between two Linux computers

> Development tools. Traffic is plain HTTP and nothing has been audited. Use them on
> a network you trust. The client saves conversations in an encrypted database, but
> the relay keeps envelopes in memory: restarting it loses those not yet collected.

Building needs a C compiler, `make` and Perl. On Debian and Ubuntu:

```bash
sudo apt install build-essential perl
```

Check first that the tests pass:

```bash
cargo test --workspace
```

## On computer A

Find its address on the local network, such as `192.168.1.10`:

```bash
hostname -I
```

Start the relay and leave it running:

```bash
cargo run -p tacita-relay -- --listen 0.0.0.0:8080
```

In a second terminal, create an invite. Use A's network address, not `localhost`:

```bash
cargo run -p tacita-cli -- invite --relay 192.168.1.10:8080
```

The first time it asks you to choose a passphrase, which protects the messages on
that computer. It cannot be recovered.

## On computer B

Copy the whole invite to B, then paste it when asked. The relay must be written
exactly as on A:

```bash
cargo run -p tacita-cli -- join --relay 192.168.1.10:8080
```

Both screens show two codes: *you* on one must match *them* on the other. Then write
a message and press Enter. Ctrl+D quits.

## Continuing later

On either computer, with the relay running:

```bash
cargo run -p tacita-cli -- open
```

The latest messages appear again, and anything not sent yet leaves now. Data is in
`~/.local/share/tacita`. Each folder holds one conversation: to start another one,
or to try both sides on the same computer, choose a different folder:

```bash
cargo run -p tacita-cli -- --data /tmp/tacita-b join --relay 192.168.1.10:8080
```

## If it does not work

- **`cannot reach the relay` on B:** check from B with the command below. Any HTTP
  answer, even 404, means that the network is fine. Otherwise A's firewall is
  probably blocking port 8080.

```bash
curl -i http://192.168.1.10:8080/
```

- **`different relay`:** `--relay` is not written the same way on A and B.
- **B is ready but A does not react:** the invite was already used. Create another,
  in a new folder on both computers.
- **`already open in another program`:** close the other `tacita` using that folder.
