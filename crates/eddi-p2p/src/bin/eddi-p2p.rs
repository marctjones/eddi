use clap::{Parser, Subcommand};
use eddi_p2p::{Invite, Node, NodeConfig, PeerId, DEFAULT_RELAY_URL};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(name = "eddi-p2p")]
#[command(about = "Pair two peers with a one-time invite and reconnect from a stored contact")]
struct Cli {
    /// Application data directory for the identity key and contacts
    #[arg(long)]
    data_dir: PathBuf,
    /// Application id carried in the invite
    #[arg(long, default_value = "eddi.p2p")]
    app_id: String,
    /// Named HTTPS relay used for pairing and connect
    #[arg(long, default_value = DEFAULT_RELAY_URL)]
    relay: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Print this installation's stable peer identity
    Identity,
    /// Create a one-time invite, wait for redemption, and store the contact
    Invite {
        /// Seconds until the invite expires
        #[arg(long, default_value_t = 600)]
        ttl: u64,
    },
    /// Redeem a one-time invite and store the contact
    Join {
        /// Invite text from the other peer
        invite: String,
    },
    /// Print stored contacts
    Contacts,
    /// Wait for a paired peer to reconnect and echo one message
    Listen,
    /// Reconnect to a stored contact and exchange one message
    Connect {
        /// Paired peer id
        peer: String,
        /// Message to send after the session opens
        #[arg(long, default_value = "ping")]
        message: String,
    },
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let node =
        Node::start(NodeConfig::new(cli.app_id, cli.data_dir).with_relay_url(cli.relay)).await?;
    print_profile(&node);
    match cli.command {
        Command::Identity => {
            println!("peer_id={}", node.peer_id());
        }
        Command::Invite { ttl } => {
            println!("peer_id={}", node.peer_id());
            let pending = node.invite(Duration::from_secs(ttl)).await?;
            println!("invite={}", pending.invite());
            let peer = pending.accepted().await?;
            println!("paired_peer={peer}");
            print_contacts(&node).await;
        }
        Command::Join { invite } => {
            println!("peer_id={}", node.peer_id());
            let invite: Invite = invite.parse()?;
            let peer = node.join(&invite).await?;
            println!("paired_peer={peer}");
            print_contacts(&node).await;
        }
        Command::Contacts => {
            println!("peer_id={}", node.peer_id());
            print_contacts(&node).await;
        }
        Command::Listen => {
            println!("peer_id={}", node.peer_id());
            print_contacts(&node).await;
            println!("waiting_for_paired_peer");
            let conn = node.accept().await?;
            println!("reconnected_peer={}", conn.peer());
            print_path(&conn);
            let message = conn.recv().await?;
            println!("received={}", String::from_utf8_lossy(&message));
            conn.send(b"pong").await?;
            println!("sent=pong");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), conn.closed()).await;
        }
        Command::Connect { peer, message } => {
            println!("peer_id={}", node.peer_id());
            print_contacts(&node).await;
            let peer: PeerId = peer.parse()?;
            let conn = node.connect(peer).await?;
            println!("reconnected_peer={}", conn.peer());
            print_path(&conn);
            conn.send(message.as_bytes()).await?;
            println!("sent={message}");
            let reply = conn.recv().await?;
            println!("received={}", String::from_utf8_lossy(&reply));
            conn.close();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), conn.closed()).await;
        }
    }
    node.close().await;
    Ok(())
}

fn print_profile(node: &Node) {
    println!("profile=corporate");
    println!("relay={}", node.relay_url());
    println!("udp={}", if node.udp_enabled() { "on" } else { "off" });
    println!("tor={}", if node.tor_enabled() { "on" } else { "off" });
}

fn print_path(conn: &eddi_p2p::Connection) {
    if conn.uses_relay_path() {
        println!("path=relay");
    } else if conn.uses_ip_path() {
        println!("path=udp");
    } else {
        println!("path=unknown");
    }
    if let Some(relay) = conn.selected_relay() {
        println!("selected_relay={relay}");
    }
    println!(
        "udp_paths={}",
        if conn.uses_ip_path() {
            "present"
        } else {
            "none"
        }
    );
}

async fn print_contacts(node: &Node) {
    let contacts = node.contacts().await;
    println!("contact_count={}", contacts.len());
    for contact in contacts {
        match contact.relay_url() {
            Some(relay) => println!("contact={} relay={relay}", contact.peer_id()),
            None => println!("contact={}", contact.peer_id()),
        }
    }
}
