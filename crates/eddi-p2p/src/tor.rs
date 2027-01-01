//! Arti Tor client and optional onion host for the home profile.
//!
//! This module uses Arti. It does not implement a Tor protocol stack.
//! Onion dialing keeps the `.onion` suffix.

use crate::error::{Error, Result};
use crate::identity::restrict_dir;
use crate::onion::onion_dial_host;
use arti_client::config::TorClientConfigBuilder;
use arti_client::{DataStream, TorClient};
use futures::StreamExt;
use safelog::DisplayRedacted;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tor_cell::relaycell::msg::Connected;
use tor_hsservice::config::OnionServiceConfigBuilder;
use tor_hsservice::status::State;
use tor_hsservice::{handle_rend_requests, HsNickname, RunningOnionService, StreamRequest};
use tor_rtcompat::PreferredRuntime;

const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(90);
const ONION_READY_TIMEOUT: Duration = Duration::from_secs(120);
pub(crate) const ONION_PORT: u16 = 443;
const ONION_NICKNAME: &str = "eddi-p2p";

pub(crate) struct TorRuntime {
    client: Arc<TorClient<PreferredRuntime>>,
    onion: Option<String>,
    incoming: Option<mpsc::Receiver<DataStream>>,
    _service: Option<Arc<RunningOnionService>>,
}

impl TorRuntime {
    pub(crate) async fn start(data_dir: &Path, host: bool) -> Result<Self> {
        let root = data_dir.join("arti");
        std::fs::create_dir_all(&root).map_err(|err| Error::Storage(err.to_string()))?;
        restrict_dir(&root)?;
        let state = root.join("state");
        let cache = root.join("cache");
        std::fs::create_dir_all(&state).map_err(|err| Error::Storage(err.to_string()))?;
        std::fs::create_dir_all(&cache).map_err(|err| Error::Storage(err.to_string()))?;
        restrict_dir(&state)?;
        restrict_dir(&cache)?;
        let config = TorClientConfigBuilder::from_directories(&state, &cache)
            .build()
            .map_err(|err| Error::TorUnreachable {
                detail: err.to_string(),
            })?;
        let client = tokio::time::timeout(BOOTSTRAP_TIMEOUT, TorClient::create_bootstrapped(config))
            .await
            .map_err(|_| Error::TorUnreachable {
                detail: "timed out bootstrapping Arti".into(),
            })?
            .map_err(|err| Error::TorUnreachable {
                detail: err.to_string(),
            })?;

        if !host {
            return Ok(Self {
                client,
                onion: None,
                incoming: None,
                _service: None,
            });
        }

        let nickname: HsNickname = ONION_NICKNAME.parse().map_err(|err| Error::Config(format!(
            "invalid onion nickname: {err}"
        )))?;
        let svc_config = OnionServiceConfigBuilder::default()
            .nickname(nickname)
            .build()
            .map_err(|err| Error::TorUnreachable {
                detail: err.to_string(),
            })?;
        let (service, rend_requests) = client
            .launch_onion_service(svc_config)
            .map_err(|err| Error::TorUnreachable {
                detail: err.to_string(),
            })?
            .ok_or_else(|| Error::TorUnreachable {
                detail: "onion service is disabled".into(),
            })?;

        let onion = tokio::time::timeout(ONION_READY_TIMEOUT, async {
            loop {
                if let Some(addr) = service.onion_address() {
                    if matches!(
                        service.status().state(),
                        State::Running | State::DegradedReachable
                    ) {
                        return onion_dial_host(&addr.display_unredacted().to_string());
                    }
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .map_err(|_| Error::TorUnreachable {
            detail: "timed out waiting for the onion service to publish".into(),
        })?;

        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(async move {
            let mut requests = handle_rend_requests(rend_requests);
            while let Some(request) = requests.next().await {
                if let Some(stream) = accept_onion_stream(request).await {
                    if tx.send(stream).await.is_err() {
                        break;
                    }
                }
            }
        });

        Ok(Self {
            client,
            onion: Some(onion),
            incoming: Some(rx),
            _service: Some(service),
        })
    }

    pub(crate) fn onion(&self) -> Option<&str> {
        self.onion.as_deref()
    }

    pub(crate) fn take_incoming(&mut self) -> Option<mpsc::Receiver<DataStream>> {
        self.incoming.take()
    }

    pub(crate) async fn dial_onion(&self, onion: &str) -> Result<DataStream> {
        let host = onion_dial_host(onion);
        if !host.to_ascii_lowercase().ends_with(".onion") {
            return Err(Error::Connection(
                "onion dial must keep the .onion suffix".into(),
            ));
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
        let mut last = String::new();
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(
                Duration::from_secs(30),
                self.client.connect((host.as_str(), ONION_PORT)),
            )
            .await
            {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(err)) => last = err.to_string(),
                Err(_) => last = format!("timed out dialing {host}"),
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        Err(Error::Unreachable(if last.is_empty() {
            format!("timed out dialing {host}")
        } else {
            last
        }))
    }
}

async fn accept_onion_stream(request: StreamRequest) -> Option<DataStream> {
    match request.request() {
        tor_proto::stream::IncomingStreamRequest::Begin(begin)
            if begin.port().get() == ONION_PORT =>
        {
            request.accept(Connected::new_empty()).await.ok()
        }
        _ => {
            let _ = request.shutdown_circuit();
            None
        }
    }
}

