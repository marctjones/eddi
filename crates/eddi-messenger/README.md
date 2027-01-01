# eddi-messenger

This crate is the example messenger on `eddi-p2p`.

Identity, one-time invite pairing, stored contacts, and connect come from the peer library. Message history and delivery belong to this application. The messenger stores history in `messages.json` under its data directory. It does not use the unfinished message-server broker, short code, fortress tokens, or the simulated `eddi-msgsrv` `connect`, `send`, `receive`, and `listen` commands.

Corporate and unknown networks stay on the named HTTPS relay default, with UDP and Tor off. Home mode is selected with `--profile home`.

## Commands

Build from the repository root:

```bash
cargo build -p eddi-messenger --bin eddi-messenger
```

Print a stable identity:

```bash
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-a identity
```

Create an invite and wait for the other peer. `invite` blocks until the other peer joins, so run `join` in a second terminal:

```bash
# terminal 1
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-a invite
```

```bash
# terminal 2
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-b join 'eddi1....'
```

Exchange a message after pairing. `listen --once` blocks until a message arrives, so run it in one terminal and `send` in another. The listener stores the inbound text. The sender stores the outbound text and marks it delivered after the peer acknowledges it:

```bash
# terminal 1
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-a listen --once
```

```bash
# terminal 2
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-b send --peer <peer-id> "hello"
```

Print stored history:

```bash
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-a history
```

If a send cannot reach the peer, the outbound record stays pending. Retry delivery later:

```bash
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-b deliver --peer <peer-id>
```

Select home mode on both peers:

```bash
cargo run -p eddi-messenger --bin eddi-messenger -- --data-dir /tmp/eddi-messenger-a --profile home invite
```
