//! Peer identity, one-time invite pairing, stored contacts, the corporate
//! relay default, and an optional home mode.
//!
//! The public API hides iroh and Arti types. Pairing uses a one-time invite,
//! not the unfinished message-server short code. Corporate and unknown
//! networks use one named HTTPS relay, with UDP and Tor off. Home mode is
//! selected explicitly: meet on the relay, or on one peer onion when Tor is
//! enabled, then prefer a direct path, then the relay, then Tor only if
//! enabled and no faster path formed.

mod connection;
mod contact;
mod error;
mod identity;
mod invite;
mod node;
mod onion;
mod onion_tls;
mod os_proxy;
mod peer_id;
mod profile;
mod relay;
mod tor;
mod wire;

pub use connection::Connection;
pub use contact::Contact;
pub use error::{Error, Result};
pub use invite::Invite;
pub use node::{Node, NodeConfig, PendingInviteHandle};
pub use onion::onion_dial_host;
pub use peer_id::PeerId;
pub use profile::{MeetPath, Profile, TorMode};
pub use relay::DEFAULT_RELAY_URL;
