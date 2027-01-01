//! Peer identity, one-time invite pairing, stored contacts, and the
//! corporate or unknown relay default.
//!
//! The public API hides iroh and Arti types. Pairing uses a one-time invite,
//! not the unfinished message-server short code. Corporate and unknown
//! networks use one named HTTPS relay, with UDP and Tor off. Home mode and
//! messaging are outside this crate's current surface.

mod connection;
mod contact;
mod error;
mod identity;
mod invite;
mod node;
mod os_proxy;
mod peer_id;
mod relay;
mod wire;

pub use connection::Connection;
pub use contact::Contact;
pub use error::{Error, Result};
pub use invite::Invite;
pub use node::{Node, NodeConfig, PendingInviteHandle};
pub use peer_id::PeerId;
pub use relay::DEFAULT_RELAY_URL;
