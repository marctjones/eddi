//! Example messenger on `eddi-p2p`.
//!
//! Identity, pairing, and connect come from the peer library. Message history
//! and delivery belong to this application. The unfinished message-server
//! broker, short code, and simulated client commands are not used.

mod error;
mod history;
mod messenger;
mod protocol;

pub use error::{Error, Result};
pub use history::{Direction, Status, StoredMessage};
pub use messenger::{Messenger, MessengerConfig, APP_ID};
pub use protocol::{Frame, MAX_FRAME};
