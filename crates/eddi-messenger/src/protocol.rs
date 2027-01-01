use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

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
        serde_json::to_vec(self).map_err(|err| Error::Delivery(err.to_string()))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).map_err(|_| Error::UnexpectedFrame)
    }
}

#[cfg(test)]
mod tests {
    use super::Frame;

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
}
