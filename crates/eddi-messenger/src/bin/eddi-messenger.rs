use clap::{Parser, Subcommand, ValueEnum};
use eddi_messenger::{Messenger, MessengerConfig};
use eddi_p2p::{Invite, MeetPath, PeerId, Profile, TorMode, DEFAULT_RELAY_URL};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(name = "eddi-messenger")]
#[command(
    about = "Example messenger on eddi-p2p. Pairing and connect use the peer library. History and delivery belong to this application."
)]
struct Cli {
    /// Application data directory for identity, contacts, and message history
    #[arg(long)]
    data_dir: PathBuf,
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
    /// Wait for a paired peer and store inbound messages
    Listen {
        /// Store one inbound message and exit
        #[arg(long)]
        once: bool,
    },
    /// Connect to a paired peer and deliver one message
    Send {
        /// Paired peer id
        #[arg(long)]
        peer: String,
        /// Message text
        message: String,
    },
    /// Retry pending outbound messages for a paired peer
    Deliver {
        /// Paired peer id
        #[arg(long)]
        peer: String,
    },
    /// Print stored message history
    History {
        /// Limit history to one paired peer
        #[arg(long)]
        peer: Option<String>,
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
    let messenger = Messenger::start(
        MessengerConfig::new(cli.data_dir)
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
    print_profile(&messenger);
    let _ = io::stdout().flush();
    match cli.command {
        Command::Identity => {
            println!("peer_id={}", messenger.peer_id());
        }
        Command::Invite { ttl } => {
            println!("peer_id={}", messenger.peer_id());
            let pending = messenger.invite(Duration::from_secs(ttl)).await?;
            println!("invite={}", pending.invite());
            if let Some(onion) = pending.invite().onion() {
                println!("invite_onion={onion}");
            }
            let _ = io::stdout().flush();
            let peer = pending.accepted().await?;
            println!("paired_peer={peer}");
            print_contacts(&messenger).await;
        }
        Command::Join { invite } => {
            println!("peer_id={}", messenger.peer_id());
            let invite: Invite = invite.parse()?;
            if let Some(onion) = invite.onion() {
                println!("invite_onion={onion}");
            }
            let peer = messenger.join(&invite).await?;
            println!("paired_peer={peer}");
            print_contacts(&messenger).await;
        }
        Command::Contacts => {
            println!("peer_id={}", messenger.peer_id());
            print_contacts(&messenger).await;
        }
        Command::Listen { once } => {
            println!("peer_id={}", messenger.peer_id());
            print_contacts(&messenger).await;
            println!("waiting_for_paired_peer");
            let _ = io::stdout().flush();
            loop {
                let (message, conn) = messenger.receive_one().await?;
                print_path(&conn);
                print_message(&message);
                let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
                conn.close();
                if once {
                    break;
                }
                println!("waiting_for_paired_peer");
                let _ = io::stdout().flush();
            }
        }
        Command::Send { peer, message } => {
            println!("peer_id={}", messenger.peer_id());
            print_contacts(&messenger).await;
            let peer: PeerId = peer.parse()?;
            let stored = messenger.send(peer, &message).await?;
            print_message(&stored);
        }
        Command::Deliver { peer } => {
            println!("peer_id={}", messenger.peer_id());
            let peer: PeerId = peer.parse()?;
            let delivered = messenger.deliver_pending(peer).await?;
            println!("delivered_count={}", delivered.len());
            for message in delivered {
                print_message(&message);
            }
        }
        Command::History { peer } => {
            println!("peer_id={}", messenger.peer_id());
            let messages = match peer {
                Some(peer) => messenger.history_with(peer.parse()?).await,
                None => messenger.history().await,
            };
            println!("message_count={}", messages.len());
            for message in messages {
                print_message(&message);
            }
        }
    }
    messenger.close().await;
    Ok(())
}

fn print_profile(messenger: &Messenger) {
    println!("profile={}", messenger.profile().as_str());
    println!("meet={}", messenger.meet_path().as_str());
    println!("relay={}", messenger.relay_url());
    println!("udp={}", if messenger.udp_enabled() { "on" } else { "off" });
    println!("tor={}", if messenger.tor_enabled() { "on" } else { "off" });
    match messenger.onion() {
        Some(onion) => println!("onion={onion}"),
        None => println!("onion=none"),
    }
}

fn print_path(conn: &eddi_p2p::Connection) {
    println!("path={}", conn.path_name());
    if let Some(relay) = conn.selected_relay() {
        println!("selected_relay={relay}");
    }
}

fn print_message(message: &eddi_messenger::StoredMessage) {
    println!("message_id={}", message.id);
    println!("peer={}", message.peer);
    println!("direction={}", message.direction.as_str());
    println!("status={}", message.status.as_str());
    println!("sent_at={}", message.sent_at);
    println!("text={}", message.text);
}

async fn print_contacts(messenger: &Messenger) {
    let contacts = messenger.contacts().await;
    println!("contact_count={}", contacts.len());
    for contact in contacts {
        match (contact.relay_url(), contact.onion()) {
            (Some(relay), Some(onion)) => {
                println!("contact={} relay={relay} onion={onion}", contact.peer_id());
            }
            (Some(relay), None) => println!("contact={} relay={relay}", contact.peer_id()),
            (None, Some(onion)) => println!("contact={} onion={onion}", contact.peer_id()),
            (None, None) => println!("contact={}", contact.peer_id()),
        }
    }
}
