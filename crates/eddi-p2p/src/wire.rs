use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(crate) const MAX_MESSAGE: usize = 1024 * 1024;
pub(crate) const ALPN: &[u8] = b"eddi-p2p/1";

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Handshake {
    Redeem {
        app_id: String,
        secret: String,
        relay_url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        onion: Option<String>,
    },
    RedeemOk {
        relay_url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        onion: Option<String>,
    },
    RedeemErr {
        reason: String,
    },
    Hello {
        app_id: String,
        relay_url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        onion: Option<String>,
    },
    HelloOk {
        relay_url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        onion: Option<String>,
    },
    HelloErr {
        reason: String,
    },
}

pub(crate) async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> Result<()> {
    if payload.len() > MAX_MESSAGE {
        return Err(Error::MessageTooLarge(MAX_MESSAGE));
    }
    let len = (payload.len() as u32).to_be_bytes();
    writer
        .write_all(&len)
        .await
        .map_err(|err| Error::Connection(err.to_string()))?;
    writer
        .write_all(payload)
        .await
        .map_err(|err| Error::Connection(err.to_string()))?;
    writer
        .flush()
        .await
        .map_err(|err| Error::Connection(err.to_string()))?;
    Ok(())
}

pub(crate) async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|err| Error::Connection(err.to_string()))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_MESSAGE {
        return Err(Error::MessageTooLarge(MAX_MESSAGE));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .await
        .map_err(|err| Error::Connection(err.to_string()))?;
    Ok(payload)
}

pub(crate) async fn write_handshake<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &Handshake,
) -> Result<()> {
    let payload = serde_json::to_vec(message).map_err(|err| Error::Connection(err.to_string()))?;
    write_frame(writer, &payload).await
}

pub(crate) async fn read_handshake<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Handshake> {
    let payload = read_frame(reader).await?;
    serde_json::from_slice(&payload).map_err(|err| Error::Connection(err.to_string()))
}
