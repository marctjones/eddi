# Claude instructions for eddi

Follow [AGENTS.md](AGENTS.md).

The current goals are in [docs/GOALS.md](docs/GOALS.md). The peer connection design is in [docs/P2P_PLAN.md](docs/P2P_PLAN.md).

Do not continue the old message-server plan. The broker, short code, and simulated `connect`, `send`, `receive`, and `listen` commands are unfinished and are not the pairing or messaging design.

The launcher may still serve a local web application as a Tor onion over a Unix domain socket. The peer library is separate: iroh for ordinary connections, invite pairing, a corporate relay-only default, and an optional home path that can use a direct connection, a relay, or a peer onion. Messaging is the example application `eddi-messenger` on that library.
