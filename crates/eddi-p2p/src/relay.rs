use crate::error::{Error, Result};
use crate::os_proxy::system_proxy_url;
use crate::wire::ALPN;
use iroh::endpoint::presets;
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, RelayMode, RelayUrl, SecretKey, Watcher};
use std::time::Duration;

/// Experiment default for the corporate and unknown profile.
///
/// A lasting deployment should replace this with a relay the publisher runs.
pub const DEFAULT_RELAY_URL: &str = "https://use1-1.relay.n0.iroh.link";

const ONLINE_TIMEOUT: Duration = Duration::from_secs(20);

pub(crate) fn parse_named_relay(relay_url: &str) -> Result<RelayUrl> {
    let trimmed = relay_url.trim();
    if trimmed.is_empty() {
        return Err(Error::RelayBlocked {
            destination: DEFAULT_RELAY_URL.to_string(),
            detail: "named relay URL is empty".into(),
        });
    }
    let parsed: RelayUrl = trimmed.parse().map_err(|_| Error::RelayBlocked {
        destination: trimmed.to_string(),
        detail: "named relay URL is not valid".into(),
    })?;
    if parsed.scheme() != "https" {
        return Err(Error::RelayBlocked {
            destination: parsed.to_string(),
            detail: "named relay must use HTTPS".into(),
        });
    }
    Ok(parsed)
}

pub(crate) fn relay_destination(relay: &RelayUrl) -> String {
    relay
        .host_str()
        .map(str::to_string)
        .unwrap_or_else(|| relay.to_string())
}

pub(crate) fn relays_match(left: &str, right: &str) -> bool {
    match (left.parse::<RelayUrl>(), right.parse::<RelayUrl>()) {
        (Ok(left), Ok(right)) => {
            left.signature_canonical() == right.signature_canonical() || left == right
        }
        _ => normalize_relay(left) == normalize_relay(right),
    }
}

fn normalize_relay(value: &str) -> String {
    value
        .trim()
        .trim_end_matches('/')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub(crate) async fn bind_corporate_endpoint(
    secret: SecretKey,
    relay: &RelayUrl,
) -> Result<Endpoint> {
    bind_endpoint(secret, relay, false).await
}

/// Home profile: IP transports stay on so a direct UDP/QUIC path can form.
/// Port mapping stays off.
pub(crate) async fn bind_home_endpoint(secret: SecretKey, relay: &RelayUrl) -> Result<Endpoint> {
    bind_endpoint(secret, relay, true).await
}

async fn bind_endpoint(secret: SecretKey, relay: &RelayUrl, udp: bool) -> Result<Endpoint> {
    let destination = relay_destination(relay);
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .alpns(vec![ALPN.to_vec()])
        .clear_address_lookup()
        .relay_mode(RelayMode::custom([relay.clone()]))
        .portmapper_config(iroh::endpoint::PortmapperConfig::Disabled)
        .ca_tls_config(CaTlsConfig::system());

    if !udp {
        builder = builder.clear_ip_transports();
    }

    if let Some(proxy) = system_proxy_url(relay) {
        builder = builder.proxy_url(proxy);
    }

    builder.bind().await.map_err(|err| Error::RelayBlocked {
        destination,
        detail: err.to_string(),
    })
}

pub(crate) async fn wait_for_named_relay(endpoint: &Endpoint, relay: &RelayUrl) -> Result<()> {
    match tokio::time::timeout(ONLINE_TIMEOUT, endpoint.online()).await {
        Ok(()) => {
            let mut watcher = endpoint.home_relay_status();
            let connected = watcher.get().into_iter().any(|status| {
                status.is_connected() && relays_match(&status.url().to_string(), &relay.to_string())
            });
            if connected {
                Ok(())
            } else {
                Err(blocked_error(
                    endpoint,
                    relay,
                    "named relay is not connected",
                ))
            }
        }
        Err(_) => Err(blocked_error(
            endpoint,
            relay,
            "timed out reaching the named HTTPS relay",
        )),
    }
}

pub(crate) fn blocked_error(endpoint: &Endpoint, relay: &RelayUrl, fallback: &str) -> Error {
    let destination = relay_destination(relay);
    let mut watcher = endpoint.home_relay_status();
    let detail = watcher
        .get()
        .into_iter()
        .find(|status| relays_match(&status.url().to_string(), &relay.to_string()))
        .and_then(|status| status.last_error().map(ToString::to_string))
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| fallback.to_string());
    Error::RelayBlocked {
        destination,
        detail,
    }
}

pub(crate) fn named_relay_is_connected(endpoint: &Endpoint, relay: &RelayUrl) -> bool {
    let mut watcher = endpoint.home_relay_status();
    watcher.get().into_iter().any(|status| {
        status.is_connected() && relays_match(&status.url().to_string(), &relay.to_string())
    })
}

/// Map a dial failure after the named relay has already passed preflight.
///
/// A healthy relay with an offline peer is unreachable, not a blocked relay.
pub(crate) fn map_dial_failure(
    endpoint: &Endpoint,
    relay: &RelayUrl,
    err: impl std::fmt::Display,
) -> Error {
    if named_relay_is_connected(endpoint, relay) {
        Error::Unreachable(err.to_string())
    } else {
        blocked_error(endpoint, relay, &err.to_string())
    }
}

pub(crate) fn require_named_relay(configured: &RelayUrl, offered: Option<&str>) -> Result<()> {
    let Some(offered) = offered else {
        return Ok(());
    };
    if relays_match(offered, &configured.to_string()) {
        Ok(())
    } else {
        Err(Error::RelayBlocked {
            destination: offered
                .parse::<RelayUrl>()
                .map(|url| relay_destination(&url))
                .unwrap_or_else(|_| offered.to_string()),
            detail: format!(
                "this node uses only the named relay {}",
                relay_destination(configured)
            ),
        })
    }
}
