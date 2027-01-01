use crate::error::{Error, Result};
use crate::PeerId;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

const INVITE_PREFIX: &str = "eddi1.";
const INVITE_VERSION: u8 = 1;

/// One-time pairing invite. This is not the message-server short code.
#[derive(Clone, PartialEq, Eq)]
pub struct Invite {
    version: u8,
    app_id: String,
    peer_id: PeerId,
    relay_url: Option<String>,
    onion: Option<String>,
    secret: [u8; 16],
    expires_at: u64,
}

#[derive(Serialize, Deserialize)]
struct InviteWire {
    v: u8,
    app: String,
    peer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    onion: Option<String>,
    secret: String,
    exp: u64,
}

impl Invite {
    pub(crate) fn create(
        app_id: String,
        peer_id: PeerId,
        relay_url: Option<String>,
        onion: Option<String>,
        ttl_secs: u64,
    ) -> Self {
        Self {
            version: INVITE_VERSION,
            app_id,
            peer_id,
            relay_url,
            onion: onion.and_then(|value| crate::onion::normalize_onion(&value)),
            secret: rand::random(),
            expires_at: now_secs().saturating_add(ttl_secs.max(1)),
        }
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    pub fn relay_url(&self) -> Option<&str> {
        self.relay_url.as_deref()
    }

    pub fn onion(&self) -> Option<&str> {
        self.onion.as_deref()
    }

    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    pub(crate) fn secret(&self) -> &[u8; 16] {
        &self.secret
    }

    pub fn is_expired(&self) -> bool {
        now_secs() >= self.expires_at
    }
}

impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let wire = InviteWire {
            v: self.version,
            app: self.app_id.clone(),
            peer: self.peer_id.to_hex(),
            relay: self.relay_url.clone(),
            onion: self.onion.clone(),
            secret: hex::encode(self.secret),
            exp: self.expires_at,
        };
        let json = serde_json::to_vec(&wire).expect("invite wire serializes");
        write!(f, "{INVITE_PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }
}

impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Invite")
            .field("version", &self.version)
            .field("app_id", &self.app_id)
            .field("peer_id", &self.peer_id)
            .field("relay_url", &self.relay_url)
            .field("onion", &self.onion)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl FromStr for Invite {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let text = s.trim();
        let payload = text
            .strip_prefix(INVITE_PREFIX)
            .ok_or_else(|| Error::InvalidInvite("invite must start with eddi1.".into()))?;
        let json = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| Error::InvalidInvite("invite payload is not valid base64".into()))?;
        let wire: InviteWire = serde_json::from_slice(&json)
            .map_err(|_| Error::InvalidInvite("invite payload is not valid".into()))?;
        if wire.v != INVITE_VERSION {
            return Err(Error::InvalidInvite(format!(
                "unsupported invite version {}",
                wire.v
            )));
        }
        if wire.app.trim().is_empty() {
            return Err(Error::InvalidInvite(
                "invite is missing an application id".into(),
            ));
        }
        let peer_id: PeerId = wire.peer.parse()?;
        let secret_bytes = hex::decode(wire.secret)
            .map_err(|_| Error::InvalidInvite("invite secret is not valid".into()))?;
        let secret: [u8; 16] = secret_bytes
            .try_into()
            .map_err(|_| Error::InvalidInvite("invite secret must be 16 bytes".into()))?;
        if let Some(relay) = &wire.relay {
            if relay.contains("://") && looks_like_ip_locator(relay) {
                return Err(Error::InvalidInvite(
                    "invite must not carry a live IP address and port".into(),
                ));
            }
        }
        let onion = match wire.onion {
            Some(value) => {
                let host = crate::onion::onion_dial_host(&value);
                if !host.to_ascii_lowercase().ends_with(".onion") {
                    return Err(Error::InvalidInvite(
                        "invite onion name must keep the .onion suffix".into(),
                    ));
                }
                Some(host)
            }
            None => None,
        };
        Ok(Self {
            version: wire.v,
            app_id: wire.app,
            peer_id,
            relay_url: wire.relay,
            onion,
            secret,
            expires_at: wire.exp,
        })
    }
}

fn looks_like_ip_locator(value: &str) -> bool {
    value.parse::<std::net::SocketAddr>().is_ok()
        || value
            .rsplit_once("://")
            .and_then(|(_, rest)| rest.parse::<std::net::SocketAddr>().ok())
            .is_some()
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_round_trip_is_not_a_short_code() {
        let invite = Invite::create(
            "com.example.notes".into(),
            PeerId::from_bytes([7u8; 32]),
            Some("https://relay.example".into()),
            None,
            600,
        );
        let text = invite.to_string();
        assert!(text.starts_with("eddi1."));
        assert!(!text.contains('-') || text.len() > 16);
        assert_ne!(text.len(), 7);
        let parsed: Invite = text.parse().unwrap();
        assert_eq!(parsed.app_id(), "com.example.notes");
        assert_eq!(parsed.peer_id(), invite.peer_id());
        assert_eq!(parsed.relay_url(), Some("https://relay.example"));
        assert_eq!(parsed.secret(), invite.secret());
    }

    #[test]
    fn short_code_is_rejected() {
        let err = "ABC-DEF".parse::<Invite>().unwrap_err();
        assert!(matches!(err, Error::InvalidInvite(_)));
    }
}
