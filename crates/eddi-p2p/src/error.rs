use crate::PeerId;

/// Errors returned by the peer library.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("peer is not paired: {0}")]
    NotPaired(PeerId),
    #[error("peer is unreachable: {0}")]
    Unreachable(String),
    #[error("named relay {destination} is blocked: {detail}")]
    RelayBlocked { destination: String, detail: String },
    #[error("Tor is unreachable: {detail}")]
    TorUnreachable { detail: String },
    #[error("peer identity did not match the invite or contact")]
    IdentityMismatch,
    #[error("invite has expired")]
    InviteExpired,
    #[error("invite has already been used")]
    InviteUsed,
    #[error("invite is not valid: {0}")]
    InvalidInvite(String),
    #[error("invite application id does not match this node")]
    AppMismatch,
    #[error("no invite is waiting to be redeemed")]
    NoPendingInvite,
    #[error("an invite is already waiting to be redeemed")]
    InvitePending,
    #[error("identity or contact storage failed: {0}")]
    Storage(String),
    #[error("connection failed: {0}")]
    Connection(String),
    #[error("message exceeded the {0} byte limit")]
    MessageTooLarge(usize),
    #[error("{0}")]
    Config(String),
}

pub type Result<T> = std::result::Result<T, Error>;
