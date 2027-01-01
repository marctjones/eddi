use eddi_p2p::{Error, MeetPath, Node, NodeConfig, Profile, TorMode};
use std::time::Duration;
use tempfile::TempDir;

async fn start_home(dir: &TempDir, name: &str) -> Node {
    Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join(name)).with_profile(Profile::Home),
    )
    .await
    .expect("home node starts")
}

#[tokio::test]
async fn home_mode_is_selected_explicitly_and_turns_udp_on() {
    let dir = TempDir::new().unwrap();
    let corporate = Node::start(NodeConfig::new("eddi.p2p.test", dir.path().join("corp")))
        .await
        .expect("corporate node starts");
    assert_eq!(corporate.profile(), Profile::Corporate);
    assert!(!corporate.udp_enabled());
    assert!(!corporate.tor_enabled());
    corporate.close().await;

    let home = start_home(&dir, "home").await;
    assert_eq!(home.profile(), Profile::Home);
    assert!(home.udp_enabled());
    assert!(!home.tor_enabled());
    assert!(home.onion().is_none());
    home.close().await;
}

#[tokio::test]
async fn corporate_mode_refuses_tor_and_onion_meeting() {
    let dir = TempDir::new().unwrap();
    let tor = Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("tor")).with_tor(TorMode::Client),
    )
    .await;
    assert!(matches!(tor, Err(Error::Config(_))));

    let onion = Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("onion")).with_meet(MeetPath::Onion),
    )
    .await;
    assert!(matches!(onion, Err(Error::Config(_))));
}

#[tokio::test]
async fn explicit_onion_meeting_starts_when_the_named_relay_is_unreachable() {
    let dir = TempDir::new().unwrap();
    let blocked = "https://127.0.0.1:9/";

    let relay_meeting = Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("relay"))
            .with_profile(Profile::Home)
            .with_relay_url(blocked),
    )
    .await;
    assert!(
        matches!(relay_meeting, Err(Error::RelayBlocked { .. })),
        "home relay meeting should still require the named relay"
    );

    let onion = Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("onion"))
            .with_profile(Profile::Home)
            .with_tor(TorMode::Client)
            .with_meet(MeetPath::Onion)
            .with_relay_url(blocked),
    )
    .await
    .expect("explicit onion meeting should start without the named relay");
    assert_eq!(onion.meet_path(), MeetPath::Onion);
    assert!(onion.tor_enabled());
    onion.close().await;
}

#[tokio::test]
async fn onion_meeting_without_tor_is_refused() {
    let dir = TempDir::new().unwrap();
    let err = Node::start(
        NodeConfig::new("eddi.p2p.test", dir.path().join("home"))
            .with_profile(Profile::Home)
            .with_meet(MeetPath::Onion),
    )
    .await;
    assert!(matches!(err, Err(Error::Config(_))));
}

#[tokio::test]
async fn home_peers_meet_on_the_relay_then_prefer_a_direct_path() {
    let dir = TempDir::new().unwrap();
    let alice = start_home(&dir, "alice").await;
    let bob = start_home(&dir, "bob").await;
    let alice_id = alice.peer_id();
    let bob_id = bob.peer_id();

    let pending = alice.invite(Duration::from_secs(120)).await.unwrap();
    let invite = pending.invite().clone();
    assert!(invite.onion().is_none());
    let join = tokio::spawn({
        let bob = bob.clone();
        async move { bob.join(&invite).await }
    });
    assert_eq!(pending.accepted().await.unwrap(), bob_id);
    assert_eq!(join.await.unwrap().unwrap(), alice_id);

    let accept = tokio::spawn({
        let alice = alice.clone();
        async move { alice.accept().await }
    });
    let conn = bob.connect(alice_id).await.expect("home reconnect");
    assert!(
        conn.uses_ip_path() || conn.has_ip_path(),
        "home mode should form a direct path on this machine, path={}",
        conn.path_name()
    );
    assert!(!conn.uses_tor_path());
    conn.send(b"hello-home").await.unwrap();
    let incoming = accept.await.unwrap().unwrap();
    assert_eq!(incoming.peer(), bob_id);
    assert_eq!(incoming.recv().await.unwrap(), b"hello-home");
    incoming.send(b"welcome-home").await.unwrap();
    assert_eq!(conn.recv().await.unwrap(), b"welcome-home");
    conn.close();
    incoming.close();
    alice.close().await;
    bob.close().await;
}

#[test]
fn onion_dial_keeps_the_suffix() {
    let host = eddi_p2p::onion_dial_host("example.onion");
    assert!(host.ends_with(".onion"));
    assert_eq!(host, "example.onion");
    assert_ne!(host, "example");
}
