use crate::error::{Error, Result};
use crate::history::{self, Direction, Status, StoredMessage};
use crate::protocol::Frame;
use eddi_p2p::{
    Connection, Invite, MeetPath, Node, NodeConfig, PeerId, PendingInviteHandle, Profile, TorMode,
    DEFAULT_RELAY_URL,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

/// Application id carried in messenger invites.
pub const APP_ID: &str = "eddi.messenger";

/// Configuration for the example messenger. Corporate remains the default.
#[derive(Clone, Debug)]
pub struct MessengerConfig {
    pub data_dir: PathBuf,
    pub relay_url: String,
    pub profile: Profile,
    pub tor: TorMode,
    pub meet: MeetPath,
}

impl MessengerConfig {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            relay_url: DEFAULT_RELAY_URL.to_string(),
            profile: Profile::Corporate,
            tor: TorMode::Off,
            meet: MeetPath::Relay,
        }
    }

    pub fn with_relay_url(mut self, relay_url: impl Into<String>) -> Self {
        self.relay_url = relay_url.into();
        self
    }

    pub fn with_profile(mut self, profile: Profile) -> Self {
        self.profile = profile;
        self
    }

    pub fn with_tor(mut self, tor: TorMode) -> Self {
        self.tor = tor;
        self
    }

    pub fn with_meet(mut self, meet: MeetPath) -> Self {
        self.meet = meet;
        self
    }

    fn node_config(&self) -> NodeConfig {
        NodeConfig::new(APP_ID, &self.data_dir)
            .with_relay_url(&self.relay_url)
            .with_profile(self.profile)
            .with_tor(self.tor)
            .with_meet(self.meet)
    }
}

/// Example messenger. Pairing and connect use eddi-p2p. History and delivery stay here.
#[derive(Clone)]
pub struct Messenger {
    inner: Arc<Inner>,
}

struct Inner {
    node: Node,
    data_dir: PathBuf,
    history: Mutex<Vec<StoredMessage>>,
}

impl Messenger {
    pub async fn start(config: MessengerConfig) -> Result<Self> {
        let node = Node::start(config.node_config()).await?;
        let history = history::load(node.data_dir())?;
        Ok(Self {
            inner: Arc::new(Inner {
                data_dir: node.data_dir().to_path_buf(),
                node,
                history: Mutex::new(history),
            }),
        })
    }

    pub fn peer_id(&self) -> PeerId {
        self.inner.node.peer_id()
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    pub fn profile(&self) -> Profile {
        self.inner.node.profile()
    }

    pub fn meet_path(&self) -> MeetPath {
        self.inner.node.meet_path()
    }

    pub fn relay_url(&self) -> String {
        self.inner.node.relay_url()
    }

    pub fn onion(&self) -> Option<String> {
        self.inner.node.onion()
    }

    pub fn udp_enabled(&self) -> bool {
        self.inner.node.udp_enabled()
    }

    pub fn tor_enabled(&self) -> bool {
        self.inner.node.tor_enabled()
    }

    pub async fn contacts(&self) -> Vec<eddi_p2p::Contact> {
        self.inner.node.contacts().await
    }

    pub async fn invite(&self, ttl: Duration) -> Result<PendingInviteHandle> {
        Ok(self.inner.node.invite(ttl).await?)
    }

    pub async fn join(&self, invite: &Invite) -> Result<PeerId> {
        Ok(self.inner.node.join(invite).await?)
    }

    pub async fn history(&self) -> Vec<StoredMessage> {
        self.inner.history.lock().await.clone()
    }

    pub async fn history_with(&self, peer: PeerId) -> Vec<StoredMessage> {
        self.inner
            .history
            .lock()
            .await
            .iter()
            .filter(|message| message.peer == peer)
            .cloned()
            .collect()
    }

    /// Store the outbound text, connect through eddi-p2p, and deliver it.
    pub async fn send(&self, peer: PeerId, text: &str) -> Result<StoredMessage> {
        if text.is_empty() {
            return Err(Error::EmptyMessage);
        }
        if self.inner.node.contact(peer).await.is_none() {
            return Err(Error::NotPaired(peer));
        }
        let record = StoredMessage {
            id: new_id(),
            peer,
            direction: Direction::Out,
            text: text.to_string(),
            sent_at: now_secs(),
            status: Status::Pending,
        };
        Frame::Message {
            id: record.id.clone(),
            text: record.text.clone(),
            sent_at: record.sent_at,
        }
        .encode()?;
        self.append(record.clone()).await?;
        match self.deliver(&record).await {
            Ok(delivered) => Ok(delivered),
            Err(err) => Err(err),
        }
    }

    /// Retry pending outbound messages for one paired peer.
    pub async fn deliver_pending(&self, peer: PeerId) -> Result<Vec<StoredMessage>> {
        if self.inner.node.contact(peer).await.is_none() {
            return Err(Error::NotPaired(peer));
        }
        let pending: Vec<StoredMessage> = self
            .inner
            .history
            .lock()
            .await
            .iter()
            .filter(|message| {
                message.peer == peer
                    && message.direction == Direction::Out
                    && message.status == Status::Pending
            })
            .cloned()
            .collect();
        let mut delivered = Vec::new();
        for record in pending {
            delivered.push(self.deliver(&record).await?);
        }
        Ok(delivered)
    }

    /// Accept one paired session and store the inbound message.
    pub async fn receive_one(&self) -> Result<(StoredMessage, Connection)> {
        let conn = self.inner.node.accept().await?;
        let stored = self.receive_on(&conn).await?;
        Ok((stored, conn))
    }

    pub async fn close(&self) {
        self.inner.node.close().await;
    }

    async fn deliver(&self, record: &StoredMessage) -> Result<StoredMessage> {
        let conn = self.inner.node.connect(record.peer).await?;
        let frame = Frame::Message {
            id: record.id.clone(),
            text: record.text.clone(),
            sent_at: record.sent_at,
        };
        conn.send(&frame.encode()?).await?;
        let reply = Frame::decode(&conn.recv().await?)?;
        match reply {
            Frame::Ack { id } if id == record.id => {
                let delivered = self.mark_delivered(&record.id).await?;
                conn.close();
                let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
                Ok(delivered)
            }
            _ => {
                conn.close();
                Err(Error::UnexpectedFrame)
            }
        }
    }

    async fn receive_on(&self, conn: &Connection) -> Result<StoredMessage> {
        let frame = Frame::decode(&conn.recv().await?)?;
        match frame {
            Frame::Message { id, text, sent_at } => {
                if text.is_empty() {
                    return Err(Error::EmptyMessage);
                }
                Frame::Message {
                    id: id.clone(),
                    text: text.clone(),
                    sent_at,
                }
                .encode()?;
                let stored = StoredMessage {
                    id: id.clone(),
                    peer: conn.peer(),
                    direction: Direction::In,
                    text,
                    sent_at,
                    status: Status::Received,
                };
                self.append(stored.clone()).await?;
                conn.send(&Frame::Ack { id }.encode()?).await?;
                Ok(stored)
            }
            Frame::Ack { .. } => Err(Error::UnexpectedFrame),
        }
    }

    async fn append(&self, record: StoredMessage) -> Result<()> {
        let mut history = self.inner.history.lock().await;
        if history.iter().any(|item| item.id == record.id) {
            return Ok(());
        }
        history.push(record);
        if let Err(err) = history::save(&self.inner.data_dir, &history) {
            history.pop();
            return Err(err);
        }
        Ok(())
    }

    async fn mark_delivered(&self, id: &str) -> Result<StoredMessage> {
        let mut history = self.inner.history.lock().await;
        let record = history
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or_else(|| Error::Storage(format!("message {id} is missing from history")))?;
        let previous = record.status;
        record.status = Status::Delivered;
        let delivered = record.clone();
        if let Err(err) = history::save(&self.inner.data_dir, &history) {
            if let Some(record) = history.iter_mut().find(|item| item.id == id) {
                record.status = previous;
            }
            return Err(err);
        }
        Ok(delivered)
    }
}

fn new_id() -> String {
    hex::encode(rand::random::<[u8; 16]>())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
