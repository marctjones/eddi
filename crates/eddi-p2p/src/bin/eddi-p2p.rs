use clap::{Parser, Subcommand, ValueEnum};
use eddi_p2p::{Invite, MeetPath, Node, NodeConfig, PeerId, Profile, TorMode, DEFAULT_RELAY_URL};
use std::io::{self, Write};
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
    /// Network profile. Corporate is the default. Home must be selected.
    #[arg(long, value_enum, default_value_t = ProfileArg::Corporate)]
    profile: ProfileArg,
    /// Tor use on the home profile. Corporate mode keeps Tor off.
    #[arg(long, value_enum, default_value_t = TorArg::Off)]
    tor: TorArg,
    /// Meeting path. Relay is the default. Onion needs home mode and Tor.
    #[arg(long, value_enum, default_value_t = MeetArg::Relay)]
    meet: MeetArg,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ProfileArg {
    Corporate,
    Home,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum TorArg {
    Off,
    Client,
    Host,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum MeetArg {
    Relay,
    Onion,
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
    let node = Node::start(
        NodeConfig::new(cli.app_id, cli.data_dir)
            .with_relay_url(cli.relay)
            .with_profile(match cli.profile {
                ProfileArg::Corporate => Profile::Corporate,
                ProfileArg::Home => Profile::Home,
            })
            .with_tor(match cli.tor {
                TorArg::Off => TorMode::Off,
                TorArg::Client => TorMode::Client,
                TorArg::Host => TorMode::Host,
            })
            .with_meet(match cli.meet {
                MeetArg::Relay => MeetPath::Relay,
                MeetArg::Onion => MeetPath::Onion,
            }),
    )
    .await?;
    print_profile(&node);
    let _ = io::stdout().flush();
    match cli.command {
        Command::Identity => {
            println!("peer_id={}", node.peer_id());
        }
        Command::Invite { ttl } => {
            println!("peer_id={}", node.peer_id());
            let pending = node.invite(Duration::from_secs(ttl)).await?;
            println!("invite={}", pending.invite());
            if let Some(onion) = pending.invite().onion() {
                println!("invite_onion={onion}");
            }
            let _ = io::stdout().flush();
            let peer = pending.accepted().await?;
            println!("paired_peer={peer}");
            print_contacts(&node).await;
        }
        Command::Join { invite } => {
            println!("peer_id={}", node.peer_id());
            let invite: Invite = invite.parse()?;
            if let Some(onion) = invite.onion() {
                println!("invite_onion={onion}");
            }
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
    println!("profile={}", node.profile().as_str());
    println!("meet={}", node.meet_path().as_str());
    println!("relay={}", node.relay_url());
    println!("udp={}", if node.udp_enabled() { "on" } else { "off" });
    println!("tor={}", if node.tor_enabled() { "on" } else { "off" });
    match node.onion() {
        Some(onion) => println!("onion={onion}"),
        None => println!("onion=none"),
    }
}

fn print_path(conn: &eddi_p2p::Connection) {
    println!("path={}", conn.path_name());
    if let Some(relay) = conn.selected_relay() {
        println!("selected_relay={relay}");
    }
    println!(
        "udp_paths={}",
        if conn.has_ip_path() || conn.uses_ip_path() {
            "present"
        } else {
            "none"
        }
    );
    println!(
        "tor_path={}",
        if conn.uses_tor_path() { "yes" } else { "no" }
    );
}

async fn print_contacts(node: &Node) {
    let contacts = node.contacts().await;
    println!("contact_count={}", contacts.len());
    for contact in contacts {
        match (contact.relay_url(), contact.onion()) {
            (Some(relay), Some(onion)) => {
                println!(
                    "contact={} relay={relay} onion={onion}",
                    contact.peer_id()
                );
            }
            (Some(relay), None) => println!("contact={} relay={relay}", contact.peer_id()),
            (None, Some(onion)) => println!("contact={} onion={onion}", contact.peer_id()),
            (None, None) => println!("contact={}", contact.peer_id()),
        }
    }
}
