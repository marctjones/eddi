use crate::error::{Error, Result};
use crate::wire::{read_frame, write_frame};
use crate::PeerId;
use iroh::endpoint::Connection as IrohConnection;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, Notify};

const DIRECT_PATH_WAIT: Duration = Duration::from_secs(8);

type BoxedRead = Pin<Box<dyn AsyncRead + Send>>;
type BoxedWrite = Pin<Box<dyn AsyncWrite + Send>>;

enum Transport {
    Iroh(IrohConnection),
    Onion(Arc<OnionState>),
}

struct OnionState {
    closed: AtomicBool,
    notify: Notify,
}

impl OnionState {
    fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            notify: Notify::new(),
        }
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn mark_closed(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    async fn wait_closed(&self) {
        loop {
            if self.is_closed() {
                return;
            }
            self.notify.notified().await;
        }
    }
}

/// Authenticated session with a paired peer.
pub struct Connection {
    peer: PeerId,
    transport: Transport,
    send: Arc<Mutex<BoxedWrite>>,
    recv: Arc<Mutex<BoxedRead>>,
}

impl Connection {
    pub(crate) fn from_iroh(
        peer: PeerId,
        inner: IrohConnection,
        send: iroh::endpoint::SendStream,
        recv: iroh::endpoint::RecvStream,
    ) -> Self {
        Self {
            peer,
            transport: Transport::Iroh(inner),
            send: Arc::new(Mutex::new(Box::pin(send))),
            recv: Arc::new(Mutex::new(Box::pin(recv))),
        }
    }

    pub(crate) fn from_onion<S>(peer: PeerId, stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (recv, send) = tokio::io::split(stream);
        Self {
            peer,
            transport: Transport::Onion(Arc::new(OnionState::new())),
            send: Arc::new(Mutex::new(Box::pin(send))),
            recv: Arc::new(Mutex::new(Box::pin(recv))),
        }
    }

    /// Kept for the existing iroh handshake path.
    pub(crate) fn new(
        peer: PeerId,
        inner: IrohConnection,
        send: iroh::endpoint::SendStream,
        recv: iroh::endpoint::RecvStream,
    ) -> Self {
        Self::from_iroh(peer, inner, send, recv)
    }

    pub fn peer(&self) -> PeerId {
        self.peer
    }

    pub fn uses_tor_path(&self) -> bool {
        matches!(self.transport, Transport::Onion(_))
    }

    /// True when the selected path is the named HTTPS relay.
    pub fn uses_relay_path(&self) -> bool {
        match &self.transport {
            Transport::Iroh(inner) => inner
                .paths()
                .iter()
                .any(|path| path.is_selected() && path.is_relay()),
            Transport::Onion(_) => false,
        }
    }

    /// True when the selected path is a direct IP path.
    pub fn uses_ip_path(&self) -> bool {
        match &self.transport {
            Transport::Iroh(inner) => inner
                .paths()
                .iter()
                .any(|path| path.is_selected() && path.is_ip()),
            Transport::Onion(_) => false,
        }
    }

    /// True when any open path is a direct IP path.
    pub fn has_ip_path(&self) -> bool {
        match &self.transport {
            Transport::Iroh(inner) => inner.paths().iter().any(|path| path.is_ip()),
            Transport::Onion(_) => false,
        }
    }

    /// Relay URL of the selected relay path, if the session is on the relay.
    pub fn selected_relay(&self) -> Option<String> {
        match &self.transport {
            Transport::Iroh(inner) => inner.paths().iter().find_map(|path| {
                if path.is_selected() && path.is_relay() {
                    match path.remote_addr() {
                        iroh::TransportAddr::Relay(url) => Some(url.to_string()),
                        _ => None,
                    }
                } else {
                    None
                }
            }),
            Transport::Onion(_) => None,
        }
    }

    pub fn path_name(&self) -> &'static str {
        if self.uses_tor_path() {
            "tor"
        } else if self.uses_ip_path() {
            "udp"
        } else if self.uses_relay_path() {
            "relay"
        } else {
            "unknown"
        }
    }

    /// Wait until a direct path is selected, or until the timeout leaves the
    /// session on the relay.
    pub async fn prefer_direct_path(&self) {
        let Transport::Iroh(inner) = &self.transport else {
            return;
        };
        let deadline = tokio::time::Instant::now() + DIRECT_PATH_WAIT;
        while tokio::time::Instant::now() < deadline {
            if inner
                .paths()
                .iter()
                .any(|path| path.is_selected() && path.is_ip())
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn send(&self, bytes: &[u8]) -> Result<()> {
        self.ensure_open()?;
        let mut send = self.send.lock().await;
        self.ensure_open()?;
        write_frame(&mut *send, bytes).await
    }

    pub async fn recv(&self) -> Result<Vec<u8>> {
        self.ensure_open()?;
        let mut recv = self.recv.lock().await;
        self.ensure_open()?;
        read_frame(&mut *recv).await
    }

    pub fn close(&self) {
        match &self.transport {
            Transport::Iroh(inner) => inner.close(0u8.into(), b"done"),
            Transport::Onion(state) => {
                if state.is_closed() {
                    return;
                }
                state.mark_closed();
                let send = Arc::clone(&self.send);
                let state = Arc::clone(state);
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    handle.spawn(async move {
                        let mut send = send.lock().await;
                        let _ = send.shutdown().await;
                        state.notify.notify_waiters();
                    });
                }
            }
        }
    }

    pub async fn closed(&self) {
        match &self.transport {
            Transport::Iroh(inner) => {
                let _ = inner.closed().await;
            }
            Transport::Onion(state) => state.wait_closed().await,
        }
    }

    fn ensure_open(&self) -> Result<()> {
        if let Transport::Onion(state) = &self.transport {
            if state.is_closed() {
                return Err(Error::Connection("connection is closed".into()));
            }
        }
        Ok(())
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
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::Connection;
    use crate::PeerId;
    use std::time::Duration;

    #[tokio::test]
    async fn onion_close_shuts_down_the_stream() {
        let (left, right) = tokio::io::duplex(64);
        let local = Connection::from_onion(PeerId::from_bytes([1; 32]), left);
        let remote = Connection::from_onion(PeerId::from_bytes([2; 32]), right);

        local.close();
        local.closed().await;
        assert!(local.send(b"after-close").await.is_err());

        let peer_read = tokio::time::timeout(Duration::from_secs(2), remote.recv()).await;
        assert!(
            matches!(peer_read, Ok(Err(_)) | Err(_)),
            "the remote peer should observe the closed onion stream"
        );
    }
}
