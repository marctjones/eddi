# Peer connection plan

This is the design for the peer connection library. Project goals are in [GOALS.md](GOALS.md).

iroh already provides the connection layer that an eddi extension would otherwise have to invent: dial a peer by public key, encrypt the session, try a direct path, and fall back to a relay. The library uses iroh for that layer. It does not extend the unfinished message-server broker.

## What the library promises

Given a paired peer, return an encrypted connection or a clear error.

The library does not provide accounts, a people directory, offline message storage, or a user interface. Those belong to the application.

## Identity and pairing

Each installation creates an Ed25519 key and stores it in that application's data directory. The public key is the `PeerId`.

Pairing is a user action:

1. One application creates a one-time invite.
2. The user sends that invite through a channel the two people already share.
3. The other application redeems the invite while both applications are online.
4. Each side stores the other's `PeerId` and the meeting locators that peer offered.

The invite carries a format version, an application ID, the inviter's `PeerId`, a relay URL if the inviter can use one, an onion name if the inviter is hosting, the paths the inviter currently offers, a one-time secret, and an expiry. It does not carry private keys, onion keys, or a live IP address and port.

After pairing, either side can connect with the stored `PeerId`. Losing the identity key means pairing again.

Unknown peers are refused. The current message-server short code is not a pairing protocol.

## Meeting and long-term traffic

A meeting path is a stable locator. A home IP address can change, and neither home machine accepts an inbound connection from the internet until a meeting path has exchanged current addresses.

Long-term traffic is the path that carries application bytes after the meeting.

```
Invite or stored contact
        |
        v
Meeting path                         Data path
HTTPS relay                          1. direct UDP/QUIC, when allowed and successful
  or one peer's onion                2. HTTPS relay
                                     3. Tor onion, only if Tor is enabled
```

The meeting path stays available for reconnect and address refresh. It does not have to carry the whole session.

## Corporate or unknown profile

This is the default when the application does not know the network.

- Meeting and data both use the named HTTPS relay.
- No UDP bind, no hole-punch probe, and no Tor bootstrap.
- Use the operating system's certificate store and proxy settings.
- If the relay hostname, outbound HTTPS, WebSocket upgrade, or proxy is blocked, return an error that names the destination and stop.

Do not start Tor, try UDP, or try another host because the relay was blocked.

## Home profile

The user or application selects this profile. The library does not infer it from a failed corporate connection.

Meeting order:

1. The HTTPS relay, if the contact names one and the relay is reachable.
2. One peer's onion, if Tor is enabled and the relay is not the meeting path.

Direct UDP is not a meeting path.

Data order after a successful meeting:

1. Direct UDP/QUIC hole punch.
2. HTTPS relay.
3. Tor onion, if Tor is enabled and the faster paths did not form.

A failed hole punch stays on the relay, or on the onion if that was the meeting path and the relay is unavailable. A blocked named destination stops and names that destination.

One machine can host an onion as a meeting point. The other machine needs only a Tor client. Over the onion the peers prove their `PeerId`s and exchange current addresses, then try the direct path and the relay. Application traffic leaves Tor when a faster path is up. The onion remains a reconnect locator.

Dialing an onion must keep the `.onion` suffix. Stripping it makes Arti treat the name as an ordinary hostname.

## Same machine

Two processes on one machine may use a Unix domain socket, or a Windows named pipe created so remote clients are rejected. That is local communication. It is not the path between two machines.

Remote named pipes need SMB between the machines. That path is often blocked on a corporate network, and it is not a library default.

## Relays

iroh relays introduce peers and carry traffic when a direct path is unavailable. They do not store application data. The session is encrypted end to end. A relay can see connection metadata.

n0 runs free public iroh relays for development and hobby use. They are rate-limited and have no uptime guarantee. A lasting deployment should use a relay the publisher operates, or a paid relay. After a direct path forms, the session should leave the relay.

## Tor

Tor is optional. It is useful when one home machine can host an onion and the users do not want to depend on a publisher relay. It is slower to start, and it is a poor default for ongoing traffic.

Corporate networks often block Tor. The corporate profile does not start it.

Use Arti. Do not write a Tor client. Keep the `.onion` suffix on every dial. Give each application its own Arti state directory.

## Messaging

A messenger is rebuilt on this library after the connection works.

The example application is `eddi-messenger`. It uses the authenticated peer session for identity, pairing, and connect. It does not use the current fortress, broker, short code, or simulated client commands. Message history and delivery belong to the messenger.

## Launcher relationship

The existing `eddi` launcher can keep serving a local web application over a Unix socket as a Tor onion. That path does not use a local TCP listener.

The peer library speaks its own session protocol. It does not proxy peer traffic through a localhost web server.

## Implementation notes

- Hide iroh and Arti types behind the library API.
- Corporate profile: iroh with IP transports cleared and Tor off.
- Home profile: iroh with IP transports on, port mapping off.
- Tor feature: Arti client, plus optional onion host.
- Upgrade Arti before relying on it. The current tree pins an old Arti release.
- Document the destinations each profile uses, so a monitor can identify the traffic.
