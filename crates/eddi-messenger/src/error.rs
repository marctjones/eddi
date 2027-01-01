use eddi_p2p::PeerId;

/// Errors returned by the example messenger.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Peer(#[from] eddi_p2p::Error),
    #[error("peer is not paired: {0}")]
    NotPaired(PeerId),
    #[error("message history storage failed: {0}")]
    Storage(String),
    #[error("delivery failed: {0}")]
    Delivery(String),
    #[error("message text is empty")]
    EmptyMessage,
    #[error("message exceeded the {0} byte limit")]
    MessageTooLarge(usize),
    #[error("peer sent an unexpected messenger frame")]
    UnexpectedFrame,
}

pub type Result<T> = std::result::Result<T, Error>;
