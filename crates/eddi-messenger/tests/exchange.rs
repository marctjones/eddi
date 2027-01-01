use eddi_messenger::{Messenger, MessengerConfig, Status};
use eddi_p2p::Profile;
use std::time::Duration;
use tempfile::TempDir;

async fn start(dir: &TempDir, name: &str) -> Messenger {
    Messenger::start(MessengerConfig::new(dir.path().join(name)))
        .await
        .expect("messenger starts")
}

async fn pair(alice: &Messenger, bob: &Messenger) {
    let pending = alice.invite(Duration::from_secs(120)).await.unwrap();
    let invite = pending.invite().clone();
    let bob = bob.clone();
    let join = tokio::spawn(async move { bob.join(&invite).await });
    pending.accepted().await.unwrap();
    join.await.unwrap().unwrap();
}

#[tokio::test]
async fn corporate_default_keeps_udp_and_tor_off() {
    let dir = TempDir::new().unwrap();
    let messenger = start(&dir, "alice").await;
    assert_eq!(messenger.profile(), Profile::Corporate);
    assert!(!messenger.udp_enabled());
    assert!(!messenger.tor_enabled());
    messenger.close().await;
}

#[tokio::test]
async fn home_mode_stays_explicit() {
    let dir = TempDir::new().unwrap();
    let home =
        Messenger::start(MessengerConfig::new(dir.path().join("home")).with_profile(Profile::Home))
            .await
            .expect("home messenger starts");
    assert_eq!(home.profile(), Profile::Home);
    assert!(home.udp_enabled());
    assert!(!home.tor_enabled());
    home.close().await;
}

#[tokio::test]
async fn paired_peers_exchange_a_message_and_store_history() {
    let dir = TempDir::new().unwrap();
    let alice = start(&dir, "alice").await;
    let bob = start(&dir, "bob").await;
    let alice_id = alice.peer_id();
    let bob_id = bob.peer_id();
    pair(&alice, &bob).await;

    let listen = tokio::spawn({
        let alice = alice.clone();
        async move {
            let (message, conn) = alice.receive_one().await.unwrap();
            let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
            conn.close();
            message
        }
    });
    let sent = bob.send(alice_id, "hello from bob").await.unwrap();
    let received = listen.await.unwrap();

    assert_eq!(sent.text, "hello from bob");
    assert_eq!(sent.status, Status::Delivered);
    assert_eq!(received.text, "hello from bob");
    assert_eq!(received.status, Status::Received);
    assert_eq!(received.peer, bob_id);
    assert_eq!(alice.history().await.len(), 1);
    assert_eq!(bob.history().await.len(), 1);

    alice.close().await;
    bob.close().await;

    let alice = start(&dir, "alice").await;
    let bob = start(&dir, "bob").await;
    assert_eq!(alice.history().await[0].text, "hello from bob");
    assert_eq!(bob.history().await[0].status, Status::Delivered);
    alice.close().await;
    bob.close().await;
}

#[tokio::test]
async fn unknown_peer_cannot_be_sent_a_message() {
    let dir = TempDir::new().unwrap();
    let alice = start(&dir, "alice").await;
    let bob = start(&dir, "bob").await;
    let err = alice.send(bob.peer_id(), "nope").await.unwrap_err();
    assert!(matches!(err, eddi_messenger::Error::NotPaired(_)));
    alice.close().await;
    bob.close().await;
}
