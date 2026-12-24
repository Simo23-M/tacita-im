# First message between two Linux computers

> Development tools. Conversations live in memory and are lost on exit, traffic is
> plain HTTP, and nothing has been audited. Use them on a network you trust.

They work once steps 1 to 3 of the [core](../core/README.md) are implemented. Until
then the client stops with `not yet implemented`. Check first:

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

## On computer B

Copy the whole invite to B, then paste it when asked. The relay must be written
exactly as on A:

```bash
cargo run -p tacita-cli -- join --relay 192.168.1.10:8080
```

Both screens show two codes: *you* on one must match *them* on the other. Then write
a message and press Enter. Ctrl+D quits.

## If it does not work

- **`cannot reach the relay` on B:** check from B with the command below. Any HTTP
  answer, even 404, means that the network is fine. Otherwise A's firewall is
  probably blocking port 8080.

```bash
curl -i http://192.168.1.10:8080/
```

- **`different relay`:** `--relay` is not written the same way on A and B.
- **B is ready but A does not react:** the invite was already used. Create another.
