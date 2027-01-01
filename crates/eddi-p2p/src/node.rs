use crate::connection::{map_connect_error, Connection};
use crate::contact::{load_contacts, save_contacts, upsert_contact, Contact};
use crate::error::{Error, Result};
use crate::identity::Identity;
use crate::invite::{now_secs, Invite};
use crate::relay::{
    bind_corporate_endpoint, blocked_error, parse_named_relay, relay_destination,
    require_named_relay, wait_for_named_relay, DEFAULT_RELAY_URL,
};
use crate::wire::{read_handshake, write_handshake, Handshake, ALPN};
use crate::PeerId;
use iroh::{Endpoint, EndpointAddr, PublicKey, RelayUrl, SecretKey};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::sync::{oneshot, Mutex, Semaphore};

const DIAL_TIMEOUT: Duration = Duration::from_secs(30);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_IN_FLIGHT_HANDSHAKES: usize = 32;

/// Configuration for starting a peer node.
///
/// Corporate and unknown networks are the default: one named HTTPS relay,
/// UDP off, and Tor off.
#[derive(Clone, Debug)]
pub struct NodeConfig {
    pub app_id: String,
    pub data_dir: PathBuf,
    pub relay_url: String,
}

impl NodeConfig {
    pub fn new(app_id: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            app_id: app_id.into(),
            data_dir: data_dir.into(),
            relay_url: DEFAULT_RELAY_URL.to_string(),
        }
    }

    pub fn with_relay_url(mut self, relay_url: impl Into<String>) -> Self {
        self.relay_url = relay_url.into();
        self
    }
}

struct PendingInvite {
    secret: [u8; 16],
    expires_at: u64,
    used: bool,
    waiter: Option<oneshot::Sender<Result<PeerId>>>,
}

struct Inner {
    app_id: String,
    data_dir: PathBuf,
    identity: Identity,
    endpoint: Endpoint,
    relay: RelayUrl,
    contacts: Mutex<Vec<Contact>>,
    pending_invite: Mutex<Option<PendingInvite>>,
    incoming: Mutex<tokio::sync::mpsc::Receiver<Connection>>,
    incoming_tx: tokio::sync::mpsc::Sender<Connection>,
    handshake_slots: Arc<Semaphore>,
}

/// Running peer node. The public API hides iroh and Arti types.
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
}

/// Invite that has been created and is waiting for one redemption.
pub struct PendingInviteHandle {
    invite: Invite,
    accepted: oneshot::Receiver<Result<PeerId>>,
}

impl PendingInviteHandle {
    pub fn invite(&self) -> &Invite {
        &self.invite
    }

    pub async fn accepted(self) -> Result<PeerId> {
        self.accepted
            .await
            .map_err(|_| Error::Connection("invite waiter closed".into()))?
    }
}

impl Node {
    pub async fn start(config: NodeConfig) -> Result<Self> {
        if config.app_id.trim().is_empty() {
            return Err(Error::Storage("application id is required".into()));
        }
        let identity = Identity::load_or_create(&config.data_dir, &config.app_id)?;
        let contacts = load_contacts(&config.data_dir)?;
        let secret = SecretKey::from_bytes(&identity.secret_bytes());
        let relay = parse_named_relay(&config.relay_url)?;
        let endpoint = bind_corporate_endpoint(secret, &relay).await?;
        if let Err(err) = wait_for_named_relay(&endpoint, &relay).await {
            endpoint.close().await;
            return Err(err);
        }

        let (incoming_tx, incoming_rx) = tokio::sync::mpsc::channel(8);
        let node = Self {
            inner: Arc::new(Inner {
                app_id: config.app_id,
                data_dir: config.data_dir,
                identity,
                endpoint,
                relay,
                contacts: Mutex::new(contacts),
                pending_invite: Mutex::new(None),
                incoming: Mutex::new(incoming_rx),
                incoming_tx,
                handshake_slots: Arc::new(Semaphore::new(MAX_IN_FLIGHT_HANDSHAKES)),
            }),
        };
        node.spawn_accept_loop();
        Ok(node)
    }

    pub fn peer_id(&self) -> PeerId {
        self.inner.identity.peer_id()
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    /// Named HTTPS relay used for meeting and data.
    pub fn relay_url(&self) -> String {
        self.inner.relay.to_string()
    }

    /// Corporate and unknown networks keep UDP off.
    pub fn udp_enabled(&self) -> bool {
        false
    }

    /// Corporate and unknown networks keep Tor off.
    pub fn tor_enabled(&self) -> bool {
        false
    }

    pub async fn contacts(&self) -> Vec<Contact> {
        self.inner.contacts.lock().await.clone()
    }

    pub async fn contact(&self, peer: PeerId) -> Option<Contact> {
        self.inner
            .contacts
            .lock()
            .await
            .iter()
            .find(|contact| contact.peer_id() == peer)
            .cloned()
    }

    /// Create a one-time invite and wait until the caller asks for redemption.
    pub async fn invite(&self, ttl: Duration) -> Result<PendingInviteHandle> {
        let mut pending = self.inner.pending_invite.lock().await;
        if pending
            .as_ref()
            .is_some_and(|item| !item.used && now_secs() < item.expires_at)
        {
            return Err(Error::InvitePending);
        }
        let invite = Invite::create(
            self.inner.app_id.clone(),
            self.peer_id(),
            Some(self.inner.relay.to_string()),
            ttl.as_secs(),
        );
        let (tx, rx) = oneshot::channel();
        *pending = Some(PendingInvite {
            secret: *invite.secret(),
            expires_at: invite.expires_at(),
            used: false,
            waiter: Some(tx),
        });
        Ok(PendingInviteHandle {
            invite,
            accepted: rx,
        })
    }

    /// Redeem a one-time invite and store the inviter as a contact.
    pub async fn join(&self, invite: &Invite) -> Result<PeerId> {
        if invite.app_id() != self.inner.app_id {
            return Err(Error::AppMismatch);
        }
        if invite.is_expired() {
            return Err(Error::InviteExpired);
        }
        if invite.peer_id() == self.peer_id() {
            return Err(Error::InvalidInvite(
                "cannot redeem an invite from this same identity".into(),
            ));
        }
        require_named_relay(&self.inner.relay, invite.relay_url())?;
        self.ensure_named_relay().await?;

        let addr = endpoint_addr(invite.peer_id(), Some(&self.inner.relay))?;
        let destination = relay_destination(&self.inner.relay);
        let conn = tokio::time::timeout(DIAL_TIMEOUT, self.inner.endpoint.connect(addr, ALPN))
            .await
            .map_err(|_| {
                blocked_error(
                    &self.inner.endpoint,
                    &self.inner.relay,
                    "timed out dialing the inviter through the named relay",
                )
            })?
            .map_err(|err| map_connect_error(&destination, err))?;

        let remote = peer_from_public(conn.remote_id());
        if remote != invite.peer_id() {
            conn.close(1u8.into(), b"identity mismatch");
            return Err(Error::IdentityMismatch);
        }

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|err| Error::Connection(err.to_string()))?;
        write_handshake(
            &mut send,
            &Handshake::Redeem {
                app_id: self.inner.app_id.clone(),
                secret: hex::encode(invite.secret()),
                relay_url: Some(self.inner.relay.to_string()),
            },
        )
        .await?;

        match read_handshake(&mut recv).await? {
            Handshake::RedeemOk { relay_url } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(invite.peer_id(), Some(self.inner.relay.to_string()))
                    .await?;
                conn.close(0u8.into(), b"paired");
                Ok(invite.peer_id())
            }
            Handshake::RedeemErr { reason } => {
                let _ = send.finish();
                conn.close(0u8.into(), b"invite refused");
                Err(map_redeem_error(&reason))
            }
            _ => {
                conn.close(1u8.into(), b"unexpected handshake");
                Err(Error::Connection(
                    "inviter sent an unexpected handshake".into(),
                ))
            }
        }
    }

    /// Connect to a stored contact. Unknown peers are refused.
    pub async fn connect(&self, peer: PeerId) -> Result<Connection> {
        let contact = self.contact(peer).await.ok_or(Error::NotPaired(peer))?;
        require_named_relay(&self.inner.relay, contact.relay_url())?;
        self.ensure_named_relay().await?;
        let addr = endpoint_addr(peer, Some(&self.inner.relay))?;
        let destination = relay_destination(&self.inner.relay);
        let conn = tokio::time::timeout(DIAL_TIMEOUT, self.inner.endpoint.connect(addr, ALPN))
            .await
            .map_err(|_| {
                blocked_error(
                    &self.inner.endpoint,
                    &self.inner.relay,
                    "timed out dialing the paired peer through the named relay",
                )
            })?
            .map_err(|err| map_connect_error(&destination, err))?;
        let remote = peer_from_public(conn.remote_id());
        if remote != peer {
            conn.close(1u8.into(), b"identity mismatch");
            return Err(Error::IdentityMismatch);
        }
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|err| Error::Connection(err.to_string()))?;
        write_handshake(
            &mut send,
            &Handshake::Hello {
                app_id: self.inner.app_id.clone(),
                relay_url: Some(self.inner.relay.to_string()),
            },
        )
        .await?;
        match read_handshake(&mut recv).await? {
            Handshake::HelloOk { relay_url } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(peer, Some(self.inner.relay.to_string()))
                    .await?;
                Ok(Connection::new(peer, conn, send, recv))
            }
            Handshake::HelloErr { reason } => {
                let _ = send.finish();
                conn.close(0u8.into(), b"hello refused");
                if reason == "not paired" {
                    Err(Error::NotPaired(peer))
                } else {
                    Err(Error::Connection(reason))
                }
            }
            _ => {
                conn.close(1u8.into(), b"unexpected handshake");
                Err(Error::Connection(
                    "peer sent an unexpected handshake".into(),
                ))
            }
        }
    }

    /// Accept a session from a paired peer. Unknown peers never appear here.
    pub async fn accept(&self) -> Result<Connection> {
        let mut incoming = self.inner.incoming.lock().await;
        incoming
            .recv()
            .await
            .ok_or_else(|| Error::Connection("node accept loop stopped".into()))
    }

    pub async fn close(&self) {
        self.inner.endpoint.close().await;
    }

    async fn ensure_named_relay(&self) -> Result<()> {
        wait_for_named_relay(&self.inner.endpoint, &self.inner.relay).await
    }

    fn spawn_accept_loop(&self) {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            loop {
                let Some(incoming) = inner.endpoint.accept().await else {
                    break;
                };
                let Ok(permit) = Arc::clone(&inner.handshake_slots).try_acquire_owned() else {
                    incoming.refuse();
                    continue;
                };
                let inner = Arc::clone(&inner);
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Err(err) = handle_incoming(inner, incoming).await {
                        let _ = err;
                    }
                });
            }
        });
    }

    async fn store_contact(&self, peer: PeerId, relay_url: Option<String>) -> Result<()> {
        let mut contacts = self.inner.contacts.lock().await;
        upsert_contact(&mut contacts, Contact::new(peer, relay_url));
        save_contacts(&self.inner.data_dir, &contacts)
    }
}

async fn handle_incoming(inner: Arc<Inner>, incoming: iroh::endpoint::Incoming) -> Result<()> {
    let conn = tokio::time::timeout(HANDSHAKE_TIMEOUT, incoming)
        .await
        .map_err(|_| Error::Connection("timed out accepting a peer connection".into()))?
        .map_err(|err| Error::Connection(err.to_string()))?;
    let remote = peer_from_public(conn.remote_id());
    let (mut send, mut recv) = tokio::time::timeout(HANDSHAKE_TIMEOUT, conn.accept_bi())
        .await
        .map_err(|_| {
            conn.close(1u8.into(), b"handshake timeout");
            Error::Connection("timed out waiting for a handshake stream".into())
        })?
        .map_err(|err| Error::Connection(err.to_string()))?;
    let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_handshake(&mut recv))
        .await
        .map_err(|_| {
            conn.close(1u8.into(), b"handshake timeout");
            Error::Connection("timed out reading a handshake".into())
        })??;
    match handshake {
        Handshake::Redeem {
            app_id,
            secret,
            relay_url,
        } => {
            let result = redeem_invite(&inner, &app_id, &secret).await;
            match result {
                Ok(()) => {
                    require_named_relay(&inner.relay, relay_url.as_deref())?;
                    store_contact_inner(&inner, remote, Some(inner.relay.to_string())).await?;
                    write_handshake_deadline(
                        &mut send,
                        &Handshake::RedeemOk {
                            relay_url: Some(inner.relay.to_string()),
                        },
                    )
                    .await?;
                    let _ = send.finish();
                    let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
                    notify_invite_result(&inner, Ok(remote)).await;
                    Ok(())
                }
                Err(err) => {
                    write_handshake_deadline(
                        &mut send,
                        &Handshake::RedeemErr {
                            reason: redeem_reason(&err),
                        },
                    )
                    .await?;
                    let _ = send.finish();
                    let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
                    if matches!(err, Error::InviteExpired) {
                        notify_invite_result(&inner, Err(Error::InviteExpired)).await;
                    }
                    Err(err)
                }
            }
        }
        Handshake::Hello { app_id, relay_url } => {
            if app_id != inner.app_id {
                write_handshake_deadline(
                    &mut send,
                    &Handshake::HelloErr {
                        reason: "application id mismatch".into(),
                    },
                )
                .await?;
                let _ = send.finish();
                let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
                return Err(Error::AppMismatch);
            }
            let paired = inner
                .contacts
                .lock()
                .await
                .iter()
                .any(|contact| contact.peer_id() == remote);
            if !paired {
                write_handshake_deadline(
                    &mut send,
                    &Handshake::HelloErr {
                        reason: "not paired".into(),
                    },
                )
                .await?;
                let _ = send.finish();
                let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
                return Err(Error::NotPaired(remote));
            }
            require_named_relay(&inner.relay, relay_url.as_deref())?;
            store_contact_inner(&inner, remote, Some(inner.relay.to_string())).await?;
            write_handshake_deadline(
                &mut send,
                &Handshake::HelloOk {
                    relay_url: Some(inner.relay.to_string()),
                },
            )
            .await?;
            let session = Connection::new(remote, conn, send, recv);
            inner
                .incoming_tx
                .send(session)
                .await
                .map_err(|_| Error::Connection("no accept waiter".into()))?;
            Ok(())
        }
        _ => {
            conn.close(1u8.into(), b"unexpected handshake");
            Err(Error::Connection("unexpected handshake from peer".into()))
        }
    }
}

async fn redeem_invite(inner: &Inner, app_id: &str, secret_hex: &str) -> Result<()> {
    if app_id != inner.app_id {
        return Err(Error::AppMismatch);
    }
    let mut pending = inner.pending_invite.lock().await;
    let Some(invite) = pending.as_mut() else {
        return Err(Error::NoPendingInvite);
    };
    if invite.used {
        return Err(Error::InviteUsed);
    }
    if now_secs() >= invite.expires_at {
        invite.used = true;
        return Err(Error::InviteExpired);
    }
    let presented = hex::decode(secret_hex).unwrap_or_default();
    let matches = presented.len() == invite.secret.len()
        && bool::from(presented.as_slice().ct_eq(&invite.secret));
    if !matches {
        return Err(Error::InvalidInvite("invite secret did not match".into()));
    }
    invite.used = true;
    Ok(())
}

async fn notify_invite_result(inner: &Inner, result: Result<PeerId>) {
    let mut pending = inner.pending_invite.lock().await;
    if let Some(invite) = pending.as_mut() {
        if let Some(waiter) = invite.waiter.take() {
            let _ = waiter.send(result);
        }
    }
}

async fn store_contact_inner(inner: &Inner, peer: PeerId, relay_url: Option<String>) -> Result<()> {
    let mut contacts = inner.contacts.lock().await;
    upsert_contact(&mut contacts, Contact::new(peer, relay_url));
    save_contacts(&inner.data_dir, &contacts)
}

async fn write_handshake_deadline<W>(writer: &mut W, message: &Handshake) -> Result<()>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    tokio::time::timeout(HANDSHAKE_TIMEOUT, write_handshake(writer, message))
        .await
        .map_err(|_| Error::Connection("timed out writing a handshake".into()))?
}

fn endpoint_addr(peer: PeerId, relay_url: Option<&RelayUrl>) -> Result<EndpointAddr> {
    let public = PublicKey::from_bytes(peer.as_bytes())
        .map_err(|_| Error::InvalidInvite("peer id is not a valid Ed25519 public key".into()))?;
    let mut addr = EndpointAddr::new(public);
    if let Some(relay) = relay_url {
        addr = addr.with_relay_url(relay.clone());
    }
    Ok(addr)
}

fn peer_from_public(id: PublicKey) -> PeerId {
    PeerId::from_bytes(*id.as_bytes())
}

fn map_redeem_error(reason: &str) -> Error {
    match reason {
        "expired" => Error::InviteExpired,
        "used" => Error::InviteUsed,
        "app mismatch" => Error::AppMismatch,
        other => Error::InvalidInvite(other.to_string()),
    }
}

fn redeem_reason(err: &Error) -> String {
    match err {
        Error::InviteExpired => "expired".into(),
        Error::InviteUsed => "used".into(),
        Error::AppMismatch => "app mismatch".into(),
        Error::NoPendingInvite => "used".into(),
        other => other.to_string(),
    }
}
