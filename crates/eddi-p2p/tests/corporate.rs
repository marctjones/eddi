use eddi_p2p::{Error, Node, NodeConfig, DEFAULT_RELAY_URL};
use tempfile::TempDir;

#[tokio::test]
async fn blocked_named_relay_fails_and_names_the_destination() {
    let dir = TempDir::new().unwrap();
    let destination = "blocked-relay.eddi.invalid";
    let err = match Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("alice"))
            .with_relay_url(format!("https://{destination}")),
    )
    .await
    {
        Ok(_) => panic!("blocked relay should fail"),
        Err(err) => err,
    };
    match err {
        Error::RelayBlocked {
            destination: named, ..
        } => {
            assert!(
                named.contains(destination),
                "error destination {named} should name {destination}"
            );
        }
        other => panic!("expected a blocked-relay error, got {other}"),
    }
    let message = match Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("bob"))
            .with_relay_url(format!("https://{destination}")),
    )
    .await
    {
        Ok(_) => panic!("blocked relay should fail"),
        Err(err) => err.to_string(),
    };
    assert!(
        message.contains(destination),
        "blocked relay error should name the destination: {message}"
    );
}

#[tokio::test]
async fn default_profile_uses_the_named_https_relay() {
    let dir = TempDir::new().unwrap();
    let node = Node::start(NodeConfig::new("eddi.p2p.test", dir.path().join("alice")))
        .await
        .expect("default named relay is reachable");
    assert!(node.relay_url().contains("use1-1.relay.n0.iroh.link"));
    assert_eq!(DEFAULT_RELAY_URL, "https://use1-1.relay.n0.iroh.link");
    assert!(!node.udp_enabled());
    assert!(!node.tor_enabled());
    node.close().await;
}
