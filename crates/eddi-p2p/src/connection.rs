use crate::error::Result;
use crate::wire::{read_frame, write_frame};
use crate::PeerId;
use iroh::endpoint::Connection as IrohConnection;
use std::pin::Pin;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::Mutex;

const DIRECT_PATH_WAIT: Duration = Duration::from_secs(8);

type BoxedRead = Pin<Box<dyn AsyncRead + Send>>;
type BoxedWrite = Pin<Box<dyn AsyncWrite + Send>>;

enum Transport {
    Iroh(IrohConnection),
    Onion,
}

/// Authenticated session with a paired peer.
pub struct Connection {
    peer: PeerId,
    transport: Transport,
    send: Mutex<BoxedWrite>,
    recv: Mutex<BoxedRead>,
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
            send: Mutex::new(Box::pin(send)),
            recv: Mutex::new(Box::pin(recv)),
        }
    }

    pub(crate) fn from_onion<S>(peer: PeerId, stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (recv, send) = tokio::io::split(stream);
        Self {
            peer,
            transport: Transport::Onion,
            send: Mutex::new(Box::pin(send)),
            recv: Mutex::new(Box::pin(recv)),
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
        matches!(self.transport, Transport::Onion)
    }

    /// True when the selected path is the named HTTPS relay.
    pub fn uses_relay_path(&self) -> bool {
        match &self.transport {
            Transport::Iroh(inner) => inner
                .paths()
                .iter()
                .any(|path| path.is_selected() && path.is_relay()),
            Transport::Onion => false,
        }
    }

    /// True when the selected path is a direct IP path.
    pub fn uses_ip_path(&self) -> bool {
        match &self.transport {
            Transport::Iroh(inner) => inner
                .paths()
                .iter()
                .any(|path| path.is_selected() && path.is_ip()),
            Transport::Onion => false,
        }
    }

    /// True when any open path is a direct IP path.
    pub fn has_ip_path(&self) -> bool {
        match &self.transport {
            Transport::Iroh(inner) => inner.paths().iter().any(|path| path.is_ip()),
            Transport::Onion => false,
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
            Transport::Onion => None,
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
        let mut send = self.send.lock().await;
        write_frame(&mut *send, bytes).await
    }

    pub async fn recv(&self) -> Result<Vec<u8>> {
        let mut recv = self.recv.lock().await;
        read_frame(&mut *recv).await
    }

    pub fn close(&self) {
        if let Transport::Iroh(inner) = &self.transport {
            inner.close(0u8.into(), b"done");
        }
    }

    pub async fn closed(&self) {
        if let Transport::Iroh(inner) = &self.transport {
            let _ = inner.closed().await;
        }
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
