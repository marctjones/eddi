# eddi Message Server - Quick Start Guide

> The message server is unfinished. `connect`, `send`, `receive`, and `listen` report that the message server is unfinished and do not perform real peer messaging. Tor mode does not keep the onion service running. Do not use this guide as a working messenger. See [docs/GOALS.md](docs/GOALS.md) and [docs/P2P_PLAN.md](docs/P2P_PLAN.md).

This file records the unfinished message-server prototype. It is not a working messenger.

## 🚀 Quick Start

### Build

```bash
cargo build --release
```

The binary will be at `./target/release/eddi-msgsrv`

### Run Demo

```bash
./scripts/demo-msgsrv.sh
```

## 📖 Basic Usage

### 1. Create a Server (Server)

```bash
eddi-msgsrv create-server --name my-server --ttl 5
```

**Output:**
```
Creating eddi messaging server: my-server
✓ Server 'my-server' created
  Socket: /tmp/eddi-msgsrv-my-server.sock
  Message TTL: 5 minutes
  Status: Running

Press Ctrl+C to stop the server
```

### 2. Create a Broker (Handshake Server)

In a new terminal:

```bash
eddi-msgsrv create-broker --server my-server --namespace user@example.com
```

**Output:**
```
Creating broker for server: my-server
✓ Broker created

📋 Connection Details:
  Namespace: user@example.com
  Short Code: H7K-9M3
  Valid for: 120 seconds
  Broker ID: a1b2c3d4e5f6...

💡 Share with your client:
  The message server is unfinished. The connect command does not perform real peer messaging.
  eddi-msgsrv connect --code H7K-9M3 --namespace user@example.com

⏳ Waiting for client connection...
```

### 3. Connect, send, receive, and listen

These commands are unfinished. They report that the message server is unfinished and do not connect, send, receive, or listen.

```bash
eddi-msgsrv connect --code H7K-9M3 --namespace user@example.com
eddi-msgsrv send "Hello, server!"
eddi-msgsrv receive --once
eddi-msgsrv listen
```

**Output:**
```
Error: The message server is unfinished. The connect command does not perform real peer messaging.
Error: The message server is unfinished. The send command does not perform real peer messaging.
Error: The message server is unfinished. The receive command does not perform real peer messaging.
Error: The message server is unfinished. The listen command does not perform real peer messaging.
```

## 🎯 Common Commands

### Management

```bash
# List all servers
eddi-msgsrv list-servers

# Show status
eddi-msgsrv status

# List connections
eddi-msgsrv list-connections

# Stop a server
eddi-msgsrv stop-server my-server

# Cleanup
eddi-msgsrv cleanup --force
```

### Advanced

```bash
# List clients for a server
eddi-msgsrv list-clients --server my-server

# Revoke client access
eddi-msgsrv revoke-client --server my-server --code H7K-9M3

# Disconnect from server
eddi-msgsrv disconnect my-server
```

## 🛠️ Helper Scripts

### Quick Operations

```bash
# Create server
./scripts/eddi-msgsrv create-server my-server 10

# Create broker
./scripts/eddi-msgsrv create-broker my-server user@example.com

# Send message (unfinished; reports that the message server is unfinished)
./scripts/eddi-msgsrv send-message "Hello!" my-server

# Show status
./scripts/eddi-msgsrv status
```

### Run Tests

```bash
# Run all tests
cargo test

# Run integration tests
cargo test --test msgserver_tests

# Run test script
./scripts/test-msgsrv.sh
```

## 📁 File Locations

- **State database**: `~/.eddi/msgservers/state.db`
- **Unix sockets**: `/tmp/eddi-msgsrv-<name>.sock`
- **Configuration**: Stored in SQLite database

## 🔐 Security Model

### Tor-First Architecture 🧅

**Q: Do messages go over Tor by default?**

**A: The message server is unfinished. Tor mode does not keep the onion service running, and client commands do not perform real messaging.**

**Two Modes Available:**

1. **Tor Mode (Default - Recommended) 🧅**
   ```bash
   eddi-msgsrv create-server --name my-server --ttl 5
   ```
   - **Tor enabled by default** - no flags needed!
   - Gets a persistent `.onion` address
   - Accessible via Tor network for remote, anonymous access
   - Also includes Unix socket for fast local access (hybrid mode)
   - All Tor traffic encrypted and anonymized
   - Takes 30-60 seconds to bootstrap Tor on first run
   - **Recommended for production use**

2. **Local-Only Mode (Advanced Option - Development)**
   ```bash
   eddi-msgsrv create-server --name my-server --ttl 5 --local-only
   ```
   - **Disables Tor** - Unix sockets only
   - Uses **Unix Domain Sockets** (`/tmp/eddi-msgsrv-*.sock`)
   - Kernel-level IPC, **not** network sockets
   - Never touches the network stack
   - **Fast for local development/testing**
   - No Tor bootstrap delay
   - ⚠️ Not accessible remotely

**When to use what:**
- **Tor Mode** (default): Production use, remote access, anonymity, censorship resistance
- **Local-Only** (`--local-only`): Fast local development, testing, debugging
- Best practice: Use default Tor mode unless you have a specific reason not to

### Introduction Pattern

1. **Admin creates Server** → Gets persistent address
2. **Admin creates Broker** → Gets ephemeral code (2-minute lifetime)
3. **Admin shares code** → Via secure channel (phone, Signal, etc.)
4. **Client connects to Broker** → Time-based discovery
5. **Broker performs handshake** → Validates client
6. **Broker issues token** → Server access granted
7. **Broker shuts down** → No longer exposed
8. **Client connects to Server** → With access token

### Benefits

- **Attack Surface Minimization**: Broker only lives for 2 minutes
- **Server Stealth**: Main server doesn't handle authentication
- **Persistence**: Clients can reconnect without new codes
- **Token Revocation**: Remove access without restarting server

## 🌐 Network Topology

```
Tor Mode (Default) ✅:
  Server ← UDS → Client (local, fast)
           ↓
           Tor → Client (remote, secure)

  Both listeners active simultaneously (hybrid mode)!

Local-Only Mode (--local-only flag):
  Server ← UDS → Client (local only)
  Broker ← UDS → Client (local only)

  No Tor, fast development mode

Future (Broker Tor + Client Connector):
  Server ← UDS/Tor → Client
  Broker ← Tor → Client (ephemeral .onion)

  Full end-to-end Tor integration
```

## 🐛 Troubleshooting

### Connect, send, receive, or listen

These commands report that the message server is unfinished. They do not search for a broker or deliver messages.

### Connection Issues

```bash
# Check server status
eddi-msgsrv status my-server

# List active connections
eddi-msgsrv list-connections

# Check socket permissions
ls -l /tmp/eddi-msgsrv-*.sock
```

### Clean Slate

```bash
# Stop all servers
eddi-msgsrv cleanup --force

# Remove state (nuclear option)
rm -rf ~/.eddi/msgservers

# Remove sockets
rm -f /tmp/eddi-msgsrv-*.sock
```

## 📚 Full Documentation

See [docs/MESSAGE_SERVER.md](docs/MESSAGE_SERVER.md) for comprehensive documentation including:
- Architecture details
- Security considerations
- Advanced usage
- Tor integration
- API reference

## 🚦 What is unfinished

- `connect`, `send`, `receive`, and `listen` report that the message server is unfinished.
- Those commands do not perform real peer messaging.
- Tor mode does not keep the onion service running.
- Do not treat the broker, short code, or simulated client commands as a working messenger.

## 🔨 Do not finish this prototype

The current broker, short code, and simulated `connect`, `send`, `receive`, and `listen` commands stay unfinished. Messaging is the example application `eddi-messenger` on the peer library in [docs/P2P_PLAN.md](docs/P2P_PLAN.md).

⏳ **Daemon Modes**
- Systemd integration
- Background process management
- Auto-restart on failure

⏳ **Enhanced Security**
- PAKE authentication upgrade
- End-to-end encryption
- Forward secrecy

## 💡 Example Workflows

### Scenario 0: Remote Access via Tor 🧅 (Default)

```bash
# Create server with Tor enabled (default - no flags needed!)
eddi-msgsrv create-server --name remote-server --ttl 10

# Output:
# 🧅 Tor mode enabled (default) - server will be accessible via .onion address
# ⏳ This may take 30-60 seconds (bootstrapping Tor)...
# 💡 Use --local-only to disable Tor for fast local development
#
# ✓ Server 'remote-server' created
#   Socket: /tmp/eddi-msgsrv-remote-server.sock
#   Message TTL: 10 minutes
#   Status: Running
#
# 🧅 Onion Address: abc123def456ghijklmno789.onion
#   (Accessible via Tor network)

# These client commands report that the message server is unfinished.
eddi-msgsrv send "Hello local!" --server remote-server
eddi-msgsrv connect --code H7K-9M3 --namespace myteam@example.com
```

This scenario is not a working messenger. `send` and `connect` report that the message server is unfinished.

### Scenario 1: Team Collaboration

```bash
# Team lead creates server (Tor enabled by default)
eddi-msgsrv create-server --name team-chat --ttl 10

# For each team member, create broker
eddi-msgsrv create-broker --server team-chat --namespace alice@team.com
# Share code: H7K-9M3

eddi-msgsrv create-broker --server team-chat --namespace bob@team.com
# Share code: P2R-5X8

# Connect, send, and listen report that the message server is unfinished.
eddi-msgsrv connect --code H7K-9M3 --namespace alice@team.com --alias team-chat
eddi-msgsrv send "Hello team!" --server team-chat
eddi-msgsrv listen --server team-chat
```

### Scenario 2: Ephemeral Coordination

```bash
# Quick server for one-time event
eddi-msgsrv create-server --name event-coord --ttl 1

# Create brokers for participants
eddi-msgsrv create-broker --server event-coord --namespace coord@event.org

# After event, cleanup
eddi-msgsrv stop-server event-coord
eddi-msgsrv cleanup --force
```

## 📄 License

MIT OR Apache-2.0

## 🤝 Contributing

This is part of the eddi project. See main README for contribution guidelines.
