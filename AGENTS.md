# Agent instructions for eddi

Read [docs/GOALS.md](docs/GOALS.md) and [docs/P2P_PLAN.md](docs/P2P_PLAN.md) before changing this repository.

## Current goal

eddi has two jobs:

1. Keep the hidden-service launcher: a local web application reachable only as a Tor onion, listening on a Unix domain socket, with no local TCP listener.
2. Add a peer connection library, `eddi-p2p`, so two desktop applications can connect on home networks and on corporate networks.
3. Rebuild messaging as the example application `eddi-messenger` on that library. History and delivery belong to the messenger.

The current message server is unfinished. Do not treat `eddi-msgsrv` as a working messenger, and do not finish its broker, short code, or simulated client commands.

## How to change the peer path

- Use iroh for ordinary peer connections. Do not rewrite hole punching or the relay protocol.
- Pair peers with a one-time invite and a stored public key.
- Corporate or unknown networks use a named HTTPS relay only. Leave UDP and Tor off. If that relay is blocked, fail and name the destination.
- Home networks may meet on the relay or on one peer's onion, then prefer a direct path, then the relay, then Tor only when Tor is enabled.
- Use Arti if Tor is required. Keep the `.onion` suffix when dialing. Do not write a Tor client.
- Same-machine IPC may use a Unix socket, or a Windows named pipe that rejects remote clients. Do not use remote named pipes as the network path.

## Constraints

- Do not require cooperation from a network administrator.
- Ordinary, identifiable traffic is acceptable.
- Do not add a fallback that tries another protocol or host because a named destination was blocked.
- Do not use SharePoint, OneDrive, corporate certificates, or a localhost TCP proxy as the peer path.
- Do not document a flag, command, or release artifact that the code does not implement.

## Historical docs

[docs/GEMINI.md](docs/GEMINI.md) is the original launcher plan. [docs/MESSAGE_SERVER.md](docs/MESSAGE_SERVER.md) and [docs/TOR_INTEGRATION.md](docs/TOR_INTEGRATION.md) describe the unfinished message server. Where those files disagree with `docs/GOALS.md` or `docs/P2P_PLAN.md`, the current goals and plan win.
