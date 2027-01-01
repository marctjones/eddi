use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

/// Matches the eddi-p2p frame limit. The messenger rejects a larger encoded frame
/// before it stores the text.
pub const MAX_FRAME: usize = 1024 * 1024;

/// Messenger frames carried on an authenticated eddi-p2p session.
/// Identity, pairing, and connect stay in the peer library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Frame {
    Message {
        id: String,
        text: String,
        sent_at: u64,
    },
    Ack {
        id: String,
    },
}

impl Frame {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self).map_err(|err| Error::Delivery(err.to_string()))?;
        if bytes.len() > MAX_FRAME {
            return Err(Error::MessageTooLarge(MAX_FRAME));
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).map_err(|_| Error::UnexpectedFrame)
    }
}

#[cfg(test)]
mod tests {
    use super::{Frame, MAX_FRAME};

    #[test]
    fn message_and_ack_round_trip() {
        let message = Frame::Message {
            id: "abc".into(),
            text: "hello".into(),
            sent_at: 7,
        };
        let decoded = Frame::decode(&message.encode().unwrap()).unwrap();
        assert_eq!(decoded, message);

        let ack = Frame::Ack { id: "abc".into() };
        let decoded = Frame::decode(&ack.encode().unwrap()).unwrap();
        assert_eq!(decoded, ack);
    }

    #[test]
    fn oversized_message_is_rejected() {
        let message = Frame::Message {
            id: "abc".into(),
            text: "x".repeat(MAX_FRAME),
            sent_at: 1,
        };
        assert!(matches!(
            message.encode(),
            Err(crate::error::Error::MessageTooLarge(MAX_FRAME))
        ));
    }
}
