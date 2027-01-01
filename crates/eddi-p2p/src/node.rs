use crate::connection::Connection;
use crate::contact::{load_contacts, save_contacts, upsert_contact, Contact};
use crate::error::{Error, Result};
use crate::identity::Identity;
use crate::invite::{now_secs, Invite};
use crate::onion::onion_dial_host;
use crate::onion_tls::OnionTls;
use crate::profile::{MeetPath, Profile, TorMode};
use crate::relay::{
    bind_corporate_endpoint, bind_home_endpoint, map_dial_failure, parse_named_relay,
    require_named_relay, wait_for_named_relay, DEFAULT_RELAY_URL,
};
use crate::tor::TorRuntime;
use crate::wire::{read_handshake, write_handshake, Handshake, ALPN};
use crate::PeerId;
use iroh::{Endpoint, EndpointAddr, PublicKey, RelayUrl, SecretKey};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, Mutex, Semaphore};

const DIAL_TIMEOUT: Duration = Duration::from_secs(30);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_IN_FLIGHT_HANDSHAKES: usize = 32;
/// Keep the onion session undelivered until an iroh upgrade can no longer
/// succeed. `connect_iroh` may spend the full dial timeout and then the
/// handshake timeout before it gives up.
const ONION_UPGRADE_WAIT: Duration = DIAL_TIMEOUT.saturating_add(HANDSHAKE_TIMEOUT);

/// Configuration for starting a peer node.
///
/// Corporate and unknown networks are the default: one named HTTPS relay,
/// UDP off, and Tor off. Home mode is selected explicitly.
#[derive(Clone, Debug)]
pub struct NodeConfig {
    pub app_id: String,
    pub data_dir: PathBuf,
    pub relay_url: String,
    pub profile: Profile,
    pub tor: TorMode,
    pub meet: MeetPath,
}

impl NodeConfig {
    pub fn new(app_id: impl Into<String>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            app_id: app_id.into(),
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
    profile: Profile,
    tor_mode: TorMode,
    meet: MeetPath,
    onion: Option<String>,
    tor: Option<TorRuntime>,
    tls: Option<OnionTls>,
    contacts: Mutex<Vec<Contact>>,
    pending_invite: Mutex<Option<PendingInvite>>,
    incoming: Mutex<tokio::sync::mpsc::Receiver<Connection>>,
    incoming_tx: tokio::sync::mpsc::Sender<Connection>,
    handshake_slots: Arc<Semaphore>,
    upgrade_waiters: Mutex<HashMap<PeerId, oneshot::Sender<Connection>>>,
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
        validate_config(&config)?;
        let identity = Identity::load_or_create(&config.data_dir, &config.app_id)?;
        let contacts = load_contacts(&config.data_dir)?;
        let secret = SecretKey::from_bytes(&identity.secret_bytes());
        let relay = parse_named_relay(&config.relay_url)?;
        let endpoint = match config.profile {
            Profile::Corporate => bind_corporate_endpoint(secret, &relay).await?,
            Profile::Home => bind_home_endpoint(secret, &relay).await?,
        };
        // Relay meeting still requires the named relay before the node starts.
        // An explicit onion meeting can start when that relay is unavailable.
        if !meets_on_onion(&config) {
            if let Err(err) = wait_for_named_relay(&endpoint, &relay).await {
                endpoint.close().await;
                return Err(err);
            }
        }

        let mut tor = None;
        let mut onion = None;
        let mut tls = None;
        let mut onion_incoming = None;
        if config.profile == Profile::Home && config.tor.enabled() {
            let mut runtime = match TorRuntime::start(&config.data_dir, config.tor.hosts()).await {
                Ok(runtime) => runtime,
                Err(err) => {
                    endpoint.close().await;
                    return Err(err);
                }
            };
            onion = runtime.onion().map(str::to_string);
            onion_incoming = runtime.take_incoming();
            tls = Some(OnionTls::new(identity.secret_bytes(), None)?);
            tor = Some(runtime);
        }

        let (incoming_tx, incoming_rx) = tokio::sync::mpsc::channel(8);
        let node = Self {
            inner: Arc::new(Inner {
                app_id: config.app_id,
                data_dir: config.data_dir,
                identity,
                endpoint,
                relay,
                profile: config.profile,
                tor_mode: config.tor,
                meet: config.meet,
                onion,
                tor,
                tls,
                contacts: Mutex::new(contacts),
                pending_invite: Mutex::new(None),
                incoming: Mutex::new(incoming_rx),
                incoming_tx,
                handshake_slots: Arc::new(Semaphore::new(MAX_IN_FLIGHT_HANDSHAKES)),
                upgrade_waiters: Mutex::new(HashMap::new()),
            }),
        };
        node.spawn_accept_loop();
        if let Some(incoming) = onion_incoming {
            node.spawn_onion_accept_loop(incoming);
        }
        Ok(node)
    }

    pub fn peer_id(&self) -> PeerId {
        self.inner.identity.peer_id()
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.data_dir
    }

    pub fn profile(&self) -> Profile {
        self.inner.profile
    }

    pub fn meet_path(&self) -> MeetPath {
        self.inner.meet
    }

    /// Named HTTPS relay used for meeting and data.
    pub fn relay_url(&self) -> String {
        self.inner.relay.to_string()
    }

    pub fn onion(&self) -> Option<String> {
        self.inner.onion.clone()
    }

    /// Home mode turns UDP on. Corporate and unknown networks keep UDP off.
    pub fn udp_enabled(&self) -> bool {
        self.inner.profile == Profile::Home
    }

    /// Tor stays off unless home mode enabled it.
    pub fn tor_enabled(&self) -> bool {
        self.inner.profile == Profile::Home && self.inner.tor_mode.enabled()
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
            self.inner.onion.clone(),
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
        if self.meeting_on_onion() {
            return self.join_onion(invite).await;
        }
        self.ensure_named_relay().await?;

        let addr = endpoint_addr(invite.peer_id(), Some(&self.inner.relay))?;
        let conn = tokio::time::timeout(DIAL_TIMEOUT, self.inner.endpoint.connect(addr, ALPN))
            .await
            .map_err(|_| {
                map_dial_failure(
                    &self.inner.endpoint,
                    &self.inner.relay,
                    "timed out dialing the inviter through the named relay",
                )
            })?
            .map_err(|err| map_dial_failure(&self.inner.endpoint, &self.inner.relay, err))?;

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
                onion: self.inner.onion.clone(),
            },
        )
        .await?;

        match read_handshake(&mut recv).await? {
            Handshake::RedeemOk { relay_url, onion } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(
                    invite.peer_id(),
                    Some(self.inner.relay.to_string()),
                    onion.or_else(|| invite.onion().map(str::to_string)),
                )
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
        if self.meeting_on_onion() {
            return self.connect_onion(peer, contact.onion()).await;
        }
        self.ensure_named_relay().await?;
        let addr = endpoint_addr(peer, Some(&self.inner.relay))?;
        let conn = tokio::time::timeout(DIAL_TIMEOUT, self.inner.endpoint.connect(addr, ALPN))
            .await
            .map_err(|_| {
                map_dial_failure(
                    &self.inner.endpoint,
                    &self.inner.relay,
                    "timed out dialing the paired peer through the named relay",
                )
            })?
            .map_err(|err| map_dial_failure(&self.inner.endpoint, &self.inner.relay, err))?;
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
                onion: self.inner.onion.clone(),
            },
        )
        .await?;
        match read_handshake(&mut recv).await? {
            Handshake::HelloOk { relay_url, onion } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(peer, Some(self.inner.relay.to_string()), onion)
                    .await?;
                let session = Connection::new(peer, conn, send, recv);
                self.prefer_faster_path(&session).await;
                Ok(session)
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
        let session = incoming
            .recv()
            .await
            .ok_or_else(|| Error::Connection("node accept loop stopped".into()))?;
        self.prefer_faster_path(&session).await;
        Ok(session)
    }

    pub async fn close(&self) {
        self.inner.endpoint.close().await;
    }

    fn meeting_on_onion(&self) -> bool {
        self.inner.profile == Profile::Home
            && self.inner.meet == MeetPath::Onion
            && self.tor_enabled()
    }

    async fn prefer_faster_path(&self, session: &Connection) {
        if self.inner.profile == Profile::Home && !session.uses_tor_path() {
            session.prefer_direct_path().await;
        }
    }

    async fn join_onion(&self, invite: &Invite) -> Result<PeerId> {
        let onion = invite.onion().ok_or_else(|| {
            Error::InvalidInvite("onion meeting needs an onion name on the invite".into())
        })?;
        let mut stream = self.dial_onion_tls(onion, invite.peer_id()).await?;
        write_handshake(
            &mut stream,
            &Handshake::Redeem {
                app_id: self.inner.app_id.clone(),
                secret: hex::encode(invite.secret()),
                relay_url: Some(self.inner.relay.to_string()),
                onion: self.inner.onion.clone(),
            },
        )
        .await?;
        match read_handshake(&mut stream).await? {
            Handshake::RedeemOk { relay_url, onion } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(
                    invite.peer_id(),
                    Some(self.inner.relay.to_string()),
                    onion.or_else(|| invite.onion().map(str::to_string)),
                )
                .await?;
                let _ = stream.shutdown().await;
                Ok(invite.peer_id())
            }
            Handshake::RedeemErr { reason } => Err(map_redeem_error(&reason)),
            _ => Err(Error::Connection(
                "inviter sent an unexpected handshake".into(),
            )),
        }
    }

    async fn connect_onion(&self, peer: PeerId, onion: Option<&str>) -> Result<Connection> {
        let onion = onion.ok_or_else(|| {
            Error::Unreachable("stored contact has no onion meeting locator".into())
        })?;
        let mut stream = self.dial_onion_tls(onion, peer).await?;
        write_handshake(
            &mut stream,
            &Handshake::Hello {
                app_id: self.inner.app_id.clone(),
                relay_url: Some(self.inner.relay.to_string()),
                onion: self.inner.onion.clone(),
            },
        )
        .await?;
        match read_handshake(&mut stream).await? {
            Handshake::HelloOk { relay_url, onion } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(peer, Some(self.inner.relay.to_string()), onion)
                    .await?;
                if let Ok(session) = self.connect_iroh(peer).await {
                    return Ok(session);
                }
                Ok(Connection::from_onion(peer, stream))
            }
            Handshake::HelloErr { reason } => {
                if reason == "not paired" {
                    Err(Error::NotPaired(peer))
                } else {
                    Err(Error::Connection(reason))
                }
            }
            _ => Err(Error::Connection(
                "peer sent an unexpected handshake".into(),
            )),
        }
    }

    async fn connect_iroh(&self, peer: PeerId) -> Result<Connection> {
        self.ensure_named_relay().await?;
        let addr = endpoint_addr(peer, Some(&self.inner.relay))?;
        let conn = tokio::time::timeout(DIAL_TIMEOUT, self.inner.endpoint.connect(addr, ALPN))
            .await
            .map_err(|_| Error::Unreachable("timed out upgrading off the onion meeting".into()))?
            .map_err(|err| Error::Unreachable(err.to_string()))?;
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
                onion: self.inner.onion.clone(),
            },
        )
        .await?;
        match read_handshake(&mut recv).await? {
            Handshake::HelloOk { relay_url, onion } => {
                require_named_relay(&self.inner.relay, relay_url.as_deref())?;
                self.store_contact(peer, Some(self.inner.relay.to_string()), onion)
                    .await?;
                let session = Connection::new(peer, conn, send, recv);
                self.prefer_faster_path(&session).await;
                Ok(session)
            }
            _ => {
                conn.close(1u8.into(), b"unexpected handshake");
                Err(Error::Connection(
                    "peer sent an unexpected handshake".into(),
                ))
            }
        }
    }

    async fn dial_onion_tls(
        &self,
        onion: &str,
        expected: PeerId,
    ) -> Result<tokio_rustls::client::TlsStream<arti_client::DataStream>> {
        if !self.tor_enabled() {
            return Err(Error::Config(
                "onion meeting needs Tor enabled on the home profile".into(),
            ));
        }
        let host = onion_dial_host(onion);
        if !host.to_ascii_lowercase().ends_with(".onion") {
            return Err(Error::Connection(
                "onion dial must keep the .onion suffix".into(),
            ));
        }
        let tor = self
            .inner
            .tor
            .as_ref()
            .ok_or_else(|| Error::Config("Tor is not running".into()))?;
        let tls = self
            .inner
            .tls
            .as_ref()
            .ok_or_else(|| Error::Config("onion TLS is not running".into()))?;
        let stream = tor.dial_onion(&host).await?;
        tls.connect(stream, expected).await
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

    fn spawn_onion_accept_loop(&self, mut incoming: tokio::sync::mpsc::Receiver<arti_client::DataStream>) {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            while let Some(stream) = incoming.recv().await {
                let Ok(permit) = Arc::clone(&inner.handshake_slots).try_acquire_owned() else {
                    continue;
                };
                let inner = Arc::clone(&inner);
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Err(err) = handle_onion_incoming(inner, stream).await {
                        let _ = err;
                    }
                });
            }
        });
    }

    async fn store_contact(
        &self,
        peer: PeerId,
        relay_url: Option<String>,
        onion: Option<String>,
    ) -> Result<()> {
        let mut contacts = self.inner.contacts.lock().await;
        upsert_contact(&mut contacts, Contact::new(peer, relay_url, onion));
        save_contacts(&self.inner.data_dir, &contacts)
    }
}

fn meets_on_onion(config: &NodeConfig) -> bool {
    config.profile == Profile::Home && config.meet == MeetPath::Onion && config.tor.enabled()
}

fn validate_config(config: &NodeConfig) -> Result<()> {
    if config.profile == Profile::Corporate {
        if config.tor != TorMode::Off {
            return Err(Error::Config(
                "corporate and unknown networks keep Tor off".into(),
            ));
        }
        if config.meet != MeetPath::Relay {
            return Err(Error::Config(
                "corporate and unknown networks meet on the named relay".into(),
            ));
        }
    }
    if config.meet == MeetPath::Onion {
        if config.profile != Profile::Home {
            return Err(Error::Config(
                "onion meeting is available only in home mode".into(),
            ));
        }
        if !config.tor.enabled() {
            return Err(Error::Config(
                "onion meeting needs Tor enabled".into(),
            ));
        }
    }
    Ok(())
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
            onion,
        } => {
            let result = redeem_invite(&inner, &app_id, &secret).await;
            match result {
                Ok(()) => {
                    require_named_relay(&inner.relay, relay_url.as_deref())?;
                    store_contact_inner(
                        &inner,
                        remote,
                        Some(inner.relay.to_string()),
                        onion,
                    )
                    .await?;
                    write_handshake_deadline(
                        &mut send,
                        &Handshake::RedeemOk {
                            relay_url: Some(inner.relay.to_string()),
                            onion: inner.onion.clone(),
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
        Handshake::Hello {
            app_id,
            relay_url,
            onion,
        } => {
            finish_hello_iroh(inner, conn, send, recv, remote, app_id, relay_url, onion).await
        }
        _ => {
            conn.close(1u8.into(), b"unexpected handshake");
            Err(Error::Connection("unexpected handshake from peer".into()))
        }
    }
}

async fn finish_hello_iroh(
    inner: Arc<Inner>,
    conn: iroh::endpoint::Connection,
    mut send: iroh::endpoint::SendStream,
    recv: iroh::endpoint::RecvStream,
    remote: PeerId,
    app_id: String,
    relay_url: Option<String>,
    onion: Option<String>,
) -> Result<()> {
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
    store_contact_inner(&inner, remote, Some(inner.relay.to_string()), onion).await?;
    write_handshake_deadline(
        &mut send,
        &Handshake::HelloOk {
            relay_url: Some(inner.relay.to_string()),
            onion: inner.onion.clone(),
        },
    )
    .await?;
    let session = Connection::new(remote, conn, send, recv);
    deliver_session(&inner, remote, session).await
}

async fn handle_onion_incoming(inner: Arc<Inner>, stream: arti_client::DataStream) -> Result<()> {
    let tls = inner
        .tls
        .as_ref()
        .ok_or_else(|| Error::Config("onion TLS is not running".into()))?;
    let (mut tls_stream, remote) = tokio::time::timeout(HANDSHAKE_TIMEOUT, tls.accept(stream))
        .await
        .map_err(|_| Error::Connection("timed out accepting an onion TLS session".into()))??;
    let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_handshake(&mut tls_stream))
        .await
        .map_err(|_| Error::Connection("timed out reading an onion handshake".into()))??;
    match handshake {
        Handshake::Redeem {
            app_id,
            secret,
            relay_url,
            onion,
        } => {
            let result = redeem_invite(&inner, &app_id, &secret).await;
            match result {
                Ok(()) => {
                    require_named_relay(&inner.relay, relay_url.as_deref())?;
                    store_contact_inner(
                        &inner,
                        remote,
                        Some(inner.relay.to_string()),
                        onion,
                    )
                    .await?;
                    write_handshake_deadline(
                        &mut tls_stream,
                        &Handshake::RedeemOk {
                            relay_url: Some(inner.relay.to_string()),
                            onion: inner.onion.clone(),
                        },
                    )
                    .await?;
                    let _ = tls_stream.flush().await;
                    let mut buf = [0u8; 1];
                    let _ = tokio::time::timeout(Duration::from_secs(5), tls_stream.read(&mut buf)).await;
                    notify_invite_result(&inner, Ok(remote)).await;
                    Ok(())
                }
                Err(err) => {
                    write_handshake_deadline(
                        &mut tls_stream,
                        &Handshake::RedeemErr {
                            reason: redeem_reason(&err),
                        },
                    )
                    .await?;
                    if matches!(err, Error::InviteExpired) {
                        notify_invite_result(&inner, Err(Error::InviteExpired)).await;
                    }
                    Err(err)
                }
            }
        }
        Handshake::Hello {
            app_id,
            relay_url,
            onion,
        } => {
            if app_id != inner.app_id {
                write_handshake_deadline(
                    &mut tls_stream,
                    &Handshake::HelloErr {
                        reason: "application id mismatch".into(),
                    },
                )
                .await?;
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
                    &mut tls_stream,
                    &Handshake::HelloErr {
                        reason: "not paired".into(),
                    },
                )
                .await?;
                return Err(Error::NotPaired(remote));
            }
            require_named_relay(&inner.relay, relay_url.as_deref())?;
            store_contact_inner(&inner, remote, Some(inner.relay.to_string()), onion).await?;
            let upgrade = if inner.profile == Profile::Home {
                let (tx, rx) = oneshot::channel();
                inner.upgrade_waiters.lock().await.insert(remote, tx);
                Some(rx)
            } else {
                None
            };
            write_handshake_deadline(
                &mut tls_stream,
                &Handshake::HelloOk {
                    relay_url: Some(inner.relay.to_string()),
                    onion: inner.onion.clone(),
                },
            )
            .await?;
            if let Some(rx) = upgrade {
                match tokio::time::timeout(ONION_UPGRADE_WAIT, rx).await {
                    Ok(Ok(session)) => {
                        return deliver_session(&inner, remote, session).await;
                    }
                    _ => {
                        inner.upgrade_waiters.lock().await.remove(&remote);
                    }
                }
            }
            let session = Connection::from_onion(remote, tls_stream);
            deliver_session(&inner, remote, session).await
        }
        _ => Err(Error::Connection("unexpected handshake from peer".into())),
    }
}

async fn deliver_session(inner: &Inner, peer: PeerId, session: Connection) -> Result<()> {
    if let Some(waiter) = inner.upgrade_waiters.lock().await.remove(&peer) {
        match waiter.send(session) {
            Ok(()) => return Ok(()),
            Err(session) => {
                return inner
                    .incoming_tx
                    .send(session)
                    .await
                    .map_err(|_| Error::Connection("no accept waiter".into()));
            }
        }
    }
    inner
        .incoming_tx
        .send(session)
        .await
        .map_err(|_| Error::Connection("no accept waiter".into()))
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

async fn store_contact_inner(
    inner: &Inner,
    peer: PeerId,
    relay_url: Option<String>,
    onion: Option<String>,
) -> Result<()> {
    let mut contacts = inner.contacts.lock().await;
    upsert_contact(&mut contacts, Contact::new(peer, relay_url, onion));
    save_contacts(&inner.data_dir, &contacts)
}

async fn write_handshake_deadline<W>(writer: &mut W, message: &Handshake) -> Result<()>
where
    W: AsyncWrite + Unpin,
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
