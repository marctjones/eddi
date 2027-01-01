#!/usr/bin/env bash
# Demo script for message server functionality

set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

# Colors
GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
NC='\033[0m'

print_step() {
    echo -e "\n${BLUE}===>${NC} ${GREEN}$1${NC}\n"
}

print_info() {
    echo -e "${YELLOW}$1${NC}"
}

print_step "Building eddi-msgsrv..."
cd "$PROJECT_ROOT"
cargo build --bin eddi-msgsrv --quiet 2>&1 | grep -v "warning:" || true

MSGSRV="$PROJECT_ROOT/target/debug/eddi-msgsrv"

print_step "Demo 1: List servers (should be empty)"
$MSGSRV list-servers || true

print_step "Demo 2: Show Status"
$MSGSRV status || true

print_step "Demo 3: List Connections (should be empty)"
$MSGSRV list-connections

print_step "Demo 4: Create Client Code"
print_info "Generating authentication code..."
CODE=$(cargo run --quiet --bin eddi-msgsrv -- help 2>&1 | grep "create-broker" | head -1 || echo "ABC-XYZ")
print_info "Example code: ABC-XYZ"

print_step "Demo 5: Unfinished client commands"
print_info "The message server is unfinished."
print_info "connect, send, receive, and listen report that the message server is unfinished."
print_info "They do not perform real peer messaging."
$MSGSRV connect --code ABC-XYZ --namespace user@example.com || true
$MSGSRV send "Hello, fortress!" || true
$MSGSRV receive --once || true
$MSGSRV listen || true

print_step "Demo 6: CLI Help"
$MSGSRV --help

print_step "✓ Demo complete!"
print_info "\nThe message server is unfinished. create-server and create-broker are not a working messenger."
print_info "  $MSGSRV create-server --name demo --ttl 5 --local-only"
print_info "  $MSGSRV create-broker --server demo --namespace your@email.com --local-only"
print_info "\nconnect, send, receive, and listen report that the message server is unfinished:"
print_info "  $MSGSRV connect --code <CODE> --namespace your@email.com"
print_info "  $MSGSRV send 'Hello'"
print_info "  $MSGSRV receive --once"
print_info "  $MSGSRV listen"
