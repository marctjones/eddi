# eddi-p2p

This crate holds a stable Ed25519 peer identity, a one-time invite, invite redemption, and a stored contact.

Two peers pair while both are online. Each side stores the other peer id and the meeting relay the peer offered. A later session reconnects from that contact. Unknown peers are refused. The public API does not expose iroh or Arti types.

This crate does not implement corporate relay mode, home mode, or messaging. It does not use the unfinished message-server short code.

## Commands

Build from the repository root:

```bash
cargo build -p eddi-p2p --bin eddi-p2p
```

Print a stable identity:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-a identity
```

Create an invite and wait for the other peer:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-a invite
```

Redeem that invite from the other peer:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-b join 'eddi1....'
```

Later, reconnect from the stored contact:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-a listen
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-b connect <peer-id>
```
