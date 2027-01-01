//! Peer identity, one-time invite pairing, and stored contacts.
//!
//! The public API hides iroh and Arti types. Pairing uses a one-time invite,
//! not the unfinished message-server short code. Corporate relay mode, home
//! mode, and messaging are outside this crate's current surface.

mod connection;
mod contact;
mod error;
mod identity;
mod invite;
mod node;
mod peer_id;
mod wire;

pub use connection::Connection;
pub use contact::Contact;
pub use error::{Error, Result};
pub use invite::Invite;
pub use node::{Node, NodeConfig, PendingInviteHandle};
pub use peer_id::PeerId;
