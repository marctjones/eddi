use eddi_p2p::{Error, Invite, Node, NodeConfig};
use std::time::Duration;
use tempfile::TempDir;

async fn start_node(dir: &TempDir, name: &str) -> Node {
    Node::start(NodeConfig::new("eddi.p2p.test", dir.path().join(name)))
        .await
        .expect("node starts")
}

#[tokio::test]
async fn identity_is_stable_across_restart() {
    let dir = TempDir::new().unwrap();
    let first = start_node(&dir, "alice").await;
    let peer = first.peer_id();
    first.close().await;

    let second = start_node(&dir, "alice").await;
    assert_eq!(second.peer_id(), peer);
    second.close().await;

    let key = std::fs::read(dir.path().join("alice").join("identity.key")).unwrap();
    assert_eq!(key.len(), 32);
    assert!(!dir.path().join("alice").join("identity.key.tmp").exists());

    std::fs::write(dir.path().join("alice").join("identity.key.tmp"), [7u8; 8]).unwrap();
    let third = start_node(&dir, "alice").await;
    assert_eq!(third.peer_id(), peer);
    third.close().await;
    assert_eq!(
        std::fs::read(dir.path().join("alice").join("identity.key")).unwrap(),
        key
    );
    assert!(!dir.path().join("alice").join("identity.key.tmp").exists());
}

#[tokio::test]
async fn peers_pair_store_contact_and_reconnect_without_a_new_invite() {
    let dir = TempDir::new().unwrap();
    let alice = start_node(&dir, "alice").await;
    let bob = start_node(&dir, "bob").await;
    let alice_id = alice.peer_id();
    let bob_id = bob.peer_id();

    let pending = alice.invite(Duration::from_secs(120)).await.unwrap();
    let invite_text = pending.invite().to_string();
    assert!(invite_text.starts_with("eddi1."));
    let invite: Invite = invite_text.parse().unwrap();

    let join = tokio::spawn({
        let bob = bob.clone();
        async move { bob.join(&invite).await }
    });
    let paired = pending.accepted().await.unwrap();
    assert_eq!(paired, bob_id);
    assert_eq!(join.await.unwrap().unwrap(), alice_id);

    assert_eq!(alice.contacts().await[0].peer_id(), bob_id);
    assert_eq!(bob.contacts().await[0].peer_id(), alice_id);
    assert!(alice.contacts().await[0]
        .relay_url()
        .is_some_and(|relay| relay.contains("use1-1.relay.n0.iroh.link")));
    assert!(!alice.udp_enabled());
    assert!(!alice.tor_enabled());

    alice.close().await;
    bob.close().await;

    let alice = start_node(&dir, "alice").await;
    let bob = start_node(&dir, "bob").await;
    assert_eq!(alice.peer_id(), alice_id);
    assert_eq!(bob.peer_id(), bob_id);
    assert_eq!(alice.contacts().await[0].peer_id(), bob_id);
    assert_eq!(bob.contacts().await[0].peer_id(), alice_id);

    let accept = tokio::spawn({
        let alice = alice.clone();
        async move { alice.accept().await }
    });
    let conn = bob.connect(alice_id).await.expect("reconnect from contact");
    assert!(conn.uses_relay_path());
    assert!(!conn.uses_ip_path());
    conn.send(b"hello-again").await.unwrap();
    let incoming = accept.await.unwrap().unwrap();
    assert_eq!(incoming.peer(), bob_id);
    assert!(incoming.uses_relay_path());
    assert!(!incoming.uses_ip_path());
    assert_eq!(incoming.recv().await.unwrap(), b"hello-again");
    incoming.send(b"welcome-back").await.unwrap();
    assert_eq!(conn.recv().await.unwrap(), b"welcome-back");
    conn.close();
    incoming.close();
    alice.close().await;
    bob.close().await;
}

#[tokio::test]
async fn reused_invite_is_refused() {
    let dir = TempDir::new().unwrap();
    let alice = start_node(&dir, "alice").await;
    let bob = start_node(&dir, "bob").await;
    let carol = start_node(&dir, "carol").await;

    let pending = alice.invite(Duration::from_secs(120)).await.unwrap();
    let invite = pending.invite().clone();
    let join = tokio::spawn({
        let bob = bob.clone();
        let invite = invite.clone();
        async move { bob.join(&invite).await }
    });
    pending.accepted().await.unwrap();
    join.await.unwrap().unwrap();

    let err = carol.join(&invite).await.unwrap_err();
    assert!(matches!(err, Error::InviteUsed));

    alice.close().await;
    bob.close().await;
    carol.close().await;
}

#[tokio::test]
async fn unknown_peer_cannot_connect() {
    let dir = TempDir::new().unwrap();
    let alice = start_node(&dir, "alice").await;
    let bob = start_node(&dir, "bob").await;
    let carol = start_node(&dir, "carol").await;

    let pending = alice.invite(Duration::from_secs(120)).await.unwrap();
    let invite = pending.invite().clone();
    let join = tokio::spawn({
        let bob = bob.clone();
        async move { bob.join(&invite).await }
    });
    pending.accepted().await.unwrap();
    join.await.unwrap().unwrap();

    let err = carol.connect(alice.peer_id()).await.unwrap_err();
    assert!(matches!(err, Error::NotPaired(_)));

    let relay = alice.contacts().await[0].relay_url().map(str::to_string);
    carol.close().await;
    let contacts = serde_json::json!({
        "contacts": [{
            "peer_id": alice.peer_id().to_string(),
            "relay_url": relay,
        }]
    });
    std::fs::write(
        dir.path().join("carol").join("contacts.json"),
        serde_json::to_vec_pretty(&contacts).unwrap(),
    )
    .unwrap();
    let carol = start_node(&dir, "carol").await;
    let err = carol.connect(alice.peer_id()).await.unwrap_err();
    assert!(matches!(err, Error::NotPaired(_)));

    alice.close().await;
    bob.close().await;
    carol.close().await;
}

#[tokio::test]
async fn offline_paired_peer_is_unreachable_when_the_relay_is_up() {
    let dir = TempDir::new().unwrap();
    let alice = start_node(&dir, "alice").await;
    let bob = start_node(&dir, "bob").await;
    let alice_id = alice.peer_id();

    let pending = alice.invite(Duration::from_secs(120)).await.unwrap();
    let invite = pending.invite().clone();
    let join = tokio::spawn({
        let bob = bob.clone();
        async move { bob.join(&invite).await }
    });
    pending.accepted().await.unwrap();
    join.await.unwrap().unwrap();

    alice.close().await;
    let err = bob.connect(alice_id).await.unwrap_err();
    assert!(
        matches!(err, Error::Unreachable(_)),
        "offline peer should be unreachable, got {err}"
    );

    bob.close().await;
}

#[tokio::test]
async fn expired_invite_is_refused() {
    let dir = TempDir::new().unwrap();
    let alice = start_node(&dir, "alice").await;
    let bob = start_node(&dir, "bob").await;

    let pending = alice.invite(Duration::from_secs(1)).await.unwrap();
    let invite = pending.invite().clone();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let err = bob.join(&invite).await.unwrap_err();
    assert!(matches!(err, Error::InviteExpired));

    alice.close().await;
    bob.close().await;
}

#[test]
fn public_invite_rejects_message_server_short_code() {
    let err = "ABC-DEF".parse::<Invite>().unwrap_err();
    assert!(matches!(err, Error::InvalidInvite(_)));
}
