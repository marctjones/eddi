# eddi-p2p

This crate holds a stable Ed25519 peer identity, a one-time invite, invite redemption, a stored contact, the corporate or unknown network default, and an optional home mode.

Two peers pair while both are online. Each side stores the other peer id and the meeting locators that peer offered. A later session reconnects from that contact. Unknown peers are refused. The public API does not expose iroh or Arti types.

Corporate and unknown networks are the default. Meeting and data use one named HTTPS relay. UDP and Tor stay off. Relay TLS uses the operating system certificate store. Relay traffic uses the operating system proxy when one is configured. If the relay hostname, WebSocket upgrade, or proxy is blocked, the library returns an error that names that destination and stops. It does not fall back to Tor, UDP, or another host.

Home mode is selected with `--profile home`. The library does not infer home mode from a failed corporate connection. Home peers meet on the named relay, or on one peer onion when Tor is enabled and `--meet onion` is selected. After introduction they prefer a direct UDP/QUIC path, then the relay, then Tor only when Tor is enabled and no faster path formed. Port mapping stays off. Onion dialing keeps the `.onion` suffix. Tor uses Arti.

The default named relay is `https://use1-1.relay.n0.iroh.link`. That public relay is for experiments. A lasting deployment should use a relay the publisher runs. Pass `--relay` to name a different HTTPS relay. Both peers must use the same named relay.

This crate does not implement messaging. The example messenger is `eddi-messenger`. It does not use the unfinished message-server short code.

Destinations the corporate profile uses:

- The named relay hostname, outbound HTTPS on TCP 443, upgraded to a WebSocket
- DNS for that hostname
- The operating system proxy, when the machine is configured to use one

Destinations the home profile may use:

- The same named relay traffic
- Outbound UDP for hole punch and the direct QUIC session, if the punch succeeds
- If Tor is enabled: Tor directory and relay connections, and onion-service traffic if this peer hosts or dials an onion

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

Select home mode on both peers:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-a --profile home invite
```

Host an onion and meet on it when Tor is enabled:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-a --profile home --tor host --meet onion invite
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-b --profile home --tor client --meet onion join 'eddi1....'
```

Name a different HTTPS relay on both peers:

```bash
cargo run -p eddi-p2p --bin eddi-p2p -- --data-dir /tmp/eddi-p2p-a --relay https://relay.example invite
```
