use crate::error::{Error, Result};
use crate::wire::{read_frame, write_frame};
use crate::PeerId;
use iroh::endpoint::{Connection as IrohConnection, RecvStream, SendStream};
use tokio::sync::Mutex;

/// Authenticated session with a paired peer.
pub struct Connection {
    peer: PeerId,
    inner: IrohConnection,
    send: Mutex<SendStream>,
    recv: Mutex<RecvStream>,
}

impl Connection {
    pub(crate) fn new(
        peer: PeerId,
        inner: IrohConnection,
        send: SendStream,
        recv: RecvStream,
    ) -> Self {
        Self {
            peer,
            inner,
            send: Mutex::new(send),
            recv: Mutex::new(recv),
        }
    }

    pub fn peer(&self) -> PeerId {
        self.peer
    }

    pub async fn send(&self, bytes: &[u8]) -> Result<()> {
        let mut send = self.send.lock().await;
        write_frame(&mut *send, bytes).await
    }

    pub async fn recv(&self) -> Result<Vec<u8>> {
        let mut recv = self.recv.lock().await;
        read_frame(&mut *recv).await
    }

    pub fn close(&self) {
        self.inner.close(0u8.into(), b"done");
    }

    pub async fn closed(&self) {
        let _ = self.inner.closed().await;
    }
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.inner.close(0u8.into(), b"done");
    }
}

pub(crate) fn map_connect_error(err: impl std::fmt::Display) -> Error {
    Error::Unreachable(err.to_string())
}
