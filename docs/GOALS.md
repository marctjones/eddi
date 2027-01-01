# eddi project goals

This is the current project goal. It replaces the earlier idea that eddi should become a messenger by finishing the message-server broker.

The original launcher goal still stands, as a separate product: expose a local web application only as a Tor onion service, with the application listening on a Unix domain socket and with no local TCP listener.

The peer-to-peer goal is new. eddi should also provide a small library that lets two desktop applications connect to each other on ordinary home networks and on corporate networks, with minimal setup, no help from a network administrator, and traffic that a monitor can identify.

## Two products

### 1. Hidden-service launcher

`eddi` remains the launcher.

- Embed Arti and publish a v3 onion service.
- Forward onion streams to a local Unix domain socket.
- The child application listens only on that socket.
- Do not add a localhost TCP port or a local HTTP proxy in front of the application.
- On Windows, the same role would use a named pipe for same-machine communication. Remote named pipes are not part of this goal.

The launcher is a hosting tool. It is not the peer connection library.

### 2. Peer connection library

A new library, `eddi-p2p`, gives an application an authenticated, encrypted connection to a paired peer, or a clear error.

- Each installation has its own key. The public key is the peer identity.
- Two people pair by exchanging a one-time invite. After that, each application stores the other public key.
- iroh carries ordinary connections. eddi does not rewrite hole punching or relay protocols.
- The public API hides iroh and Arti types.

A messenger is an application on this library. It is not the library itself. The example application is `eddi-messenger`.

## Network goals

The library must work in both of these settings:

- Two ordinary home machines on public internet connections, including cable connections behind NAT.
- Two machines on a corporate network, with no administrator cooperation and no privilege beyond what the user already has.

Monitoring is acceptable. The traffic should be ordinary and identifiable. If a network blocks a named destination, the library stops and names that destination. It does not switch to another protocol or host to get around the block.

### Corporate or unknown network

- Both applications connect outbound over HTTPS to a named relay.
- UDP hole punching and Tor stay off.
- A blocked relay, refused WebSocket upgrade, or rejected proxy is an error that names the destination.

### Home network

Meeting and long-term traffic use different paths.

- Meet on the named relay when one is configured, or on one peer's Tor onion when that peer is hosting and the users enabled Tor.
- After the peers authenticate, move the session to a direct path when hole punching works.
- If the direct path fails, keep the session on the relay.
- Use Tor for ongoing traffic only when Tor is enabled and no faster path formed.

A public iroh relay is acceptable for experiments. A lasting deployment should use a relay the publisher runs, or a paid relay. Public iroh relays are rate-limited and have no uptime guarantee.

## What stays out

- Finishing the current message-server broker, short code, time window, or simulated `connect`, `send`, `receive`, and `listen` commands.
- SharePoint or OneDrive as a meeting point.
- Corporate certificates or other setup that needs an administrator.
- Remote named pipes between desktops.
- A silent fallback to Tor, a different port, or a different host after a named destination is blocked.
- A from-scratch Tor client. If Tor is used, use Arti.

## Order of work

1. Make the launcher honest: current Arti, real key storage, restrictive sockets, compiling tests, and docs that match the code.
2. Mark the current message server unfinished.
3. Add `eddi-p2p` with identity, invite pairing, and the corporate relay path.
4. Add the home path: direct connection, relay fallback, and optional onion meeting.
5. Rebuild messaging as an example application on the library.

The design for the peer library is in [P2P_PLAN.md](P2P_PLAN.md). The original launcher plan remains in [GEMINI.md](GEMINI.md) as historical design for the hosting tool.
