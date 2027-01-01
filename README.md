# eddi

eddi has two goals. The current plan is in [docs/GOALS.md](docs/GOALS.md). The peer connection design is in [docs/P2P_PLAN.md](docs/P2P_PLAN.md).

1. **Hidden-service launcher.** Expose a local web application only as a Tor onion service. The application listens on a Unix domain socket. The launcher does not open a local TCP port.
2. **Peer connection library.** `eddi-p2p` gives each installation a stable Ed25519 peer identity. Two applications pair with a one-time invite and store the contact so a later session can reconnect without a new invite. Unknown peers are refused. Corporate and unknown networks default to the named HTTPS relay `https://use1-1.relay.n0.iroh.link`, with UDP and Tor off. If that relay is blocked, the library fails and names the destination. Home mode is selected explicitly. The example messenger `eddi-messenger` uses that library for identity, pairing, and connect. Message history and delivery belong to the messenger.

The launcher is a Linux demonstration today. The message server is unfinished: its Tor listener does not stay up, and `connect`, `send`, `receive`, and `listen` do not perform real peer messaging. Do not use `eddi-msgsrv` as a messenger. Use `eddi-messenger`.

## Quick start

This path exposes the Flask demo as a Tor onion. The demo listens only on a Unix socket. The local machine has no listening TCP ports for the app or the launcher.

You need Rust 1.92 or newer, Python 3, and outbound network access so Arti can reach the Tor network.

### 1. Build the binaries

From the repository root:

```bash
cargo build --release --bins
```

The launcher binary is `target/release/eddi`. The Tor HTTP client is `target/release/tor-http-client`.

### 2. Install the demo app

```bash
cd test-apps/flask-demo
python3 -m venv venv
./venv/bin/pip install -r requirements.txt
```

### 3. Start the local app on a Unix socket

Stay in `test-apps/flask-demo`. Bind gunicorn to a Unix socket only:

```bash
./venv/bin/gunicorn --bind unix:/tmp/eddi.sock app:app
```

Confirm the socket exists, then fetch a page through that socket:

```bash
ls -l /tmp/eddi.sock
curl --unix-socket /tmp/eddi.sock http://localhost/
```

`curl --unix-socket` talks to the socket file. It does not open a local TCP listener.

### 4. Start the launcher

In another terminal, from the repository root, connect `eddi` to that socket:

```bash
./target/release/eddi \
  --no-spawn \
  --socket /tmp/eddi.sock \
  --nickname eddi-demo \
  --key-dir "$HOME/.eddi/onion-services"
```

`--no-spawn` tells `eddi` that the app is already running. `--socket` is the Unix socket path. `--nickname` names this onion service. `--key-dir` is the directory where Arti stores that nickname's keys.

The first start can take 30-60 seconds while Arti bootstraps. When the onion is ready, `eddi` prints:

```text
Onion Address:
     http://<your-address>.onion
```

Onion keys for this run live under `$HOME/.eddi/onion-services/eddi-demo/`. Reuse the same `--key-dir` and `--nickname` to keep the same `.onion` address.

Press Ctrl+C to stop the launcher. Then stop gunicorn in the first terminal.

### 5. Fetch the onion over Tor

In a third terminal, from the repository root, replace `<your-address>` with the address `eddi` printed. Keep the `.onion` suffix:

```bash
./target/release/tor-http-client http://<your-address>.onion/
```

`tor-http-client` dials the onion through Arti and prints the page. The local app still listens only on `/tmp/eddi.sock`.

To see the launcher flags:

```bash
./target/release/eddi --help
```

## Spawn gunicorn from the launcher

If gunicorn is on `PATH`, `eddi` can start the demo itself. The app still listens only on the Unix socket:

```bash
cd test-apps/flask-demo
source venv/bin/activate
cd ../..
./target/release/eddi \
  --app-dir test-apps/flask-demo \
  --app-module app:app \
  --workers 2 \
  --socket /tmp/eddi.sock \
  --nickname eddi-demo \
  --key-dir "$HOME/.eddi/onion-services"
```

Without `--no-spawn`, `--app-dir` is required. Omit `--no-spawn` only when you want `eddi` to spawn gunicorn.

## Build and tests

```bash
./build.sh
./scripts/run-tests.sh
cargo run --bin tor-check
```

`build.sh` builds `eddi`, `eddi-msgsrv`, `tor-check`, and `tor-http-client`, then installs the Flask demo dependencies. `tor-check` bootstraps Tor and reports connectivity.

Debug logging:

```bash
RUST_LOG=debug ./target/release/eddi \
  --no-spawn \
  --socket /tmp/eddi.sock \
  --nickname eddi-demo \
  --key-dir "$HOME/.eddi/onion-services"
```

## Project structure

```
eddi/
├── src/main.rs              # eddi launcher
├── src/process.rs           # gunicorn spawn and Unix socket permissions
├── src/bin/tor-http-client.rs
├── src/bin/tor-check.rs
├── src/bin/eddi-msgsrv.rs   # unfinished message server
├── crates/eddi-p2p/         # peer identity, pairing, and connect
├── crates/eddi-messenger/   # example messenger on eddi-p2p
├── test-apps/flask-demo/    # Flask demo bound to a Unix socket
├── docs/
└── build.sh
```

## Troubleshooting

### Unix socket connection test failed

`eddi` tests the Unix socket before serving. Start the app on the same `--socket` path first, or use the spawn path above. If a stale socket file is in the way:

```bash
rm -f /tmp/eddi.sock
```

### Arti state is locked

Each nickname keeps Arti state under `--key-dir/<nickname>/state`. Another `eddi` process with the same `--key-dir` and `--nickname` holds that lock. Stop the other process, or choose a different nickname.

```bash
pgrep -af 'target/release/eddi'
```

Do not delete a live process's state files.

### Tor bootstrap timeout

Check outbound network access and DNS. Retry with `RUST_LOG=debug` on the `eddi` command.

### Flask or gunicorn missing

Rebuild the demo environment:

```bash
cd test-apps/flask-demo
rm -rf venv
python3 -m venv venv
./venv/bin/pip install -r requirements.txt
```

## Documentation

- [GOALS.md](docs/GOALS.md) - Current project goals
- [P2P_PLAN.md](docs/P2P_PLAN.md) - Peer connection design
- [UDS_CONFIGURATION.md](docs/UDS_CONFIGURATION.md) - Unix socket launcher notes
- [TESTING.md](docs/TESTING.md) - Testing guide
- [DEPLOYMENT.md](docs/DEPLOYMENT.md) - Deployment guide
- [SECURITY.md](docs/SECURITY.md) - Security documentation
- [GEMINI.md](docs/GEMINI.md) - Original launcher plan

The example messenger is `eddi-messenger`. Pair two data directories with a one-time invite, then `listen` on one peer and `send` from the other. See [crates/eddi-messenger/README.md](crates/eddi-messenger/README.md).

The message server remains unfinished. [MSGSRV_QUICKSTART.md](MSGSRV_QUICKSTART.md) records that prototype. It is not a working messenger.

## Requirements

- **Rust 1.92 or newer** - Install from [rustup.rs](https://rustup.rs/)
- **Python 3** - For the Flask demo
- **Network access** - For Arti to reach the Tor directory authorities

## License

`Cargo.toml` declares `MIT OR Apache-2.0`. This repository does not yet contain a license file.
