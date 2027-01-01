//! Tests for launcher honesty: onion dialing, key directories, and sockets.

use eddi::{
    arti_cache_dir, arti_state_dir, launcher_arti_root, onion_dial_host, restrict_unix_socket,
    unique_process_arti_root,
};
use std::path::{Path, PathBuf};

#[test]
fn onion_dial_keeps_suffix() {
    let host = onion_dial_host("expyuzz4wqqyqhjn.onion");
    assert!(host.ends_with(".onion"));
    assert_eq!(host, "expyuzz4wqqyqhjn.onion");
}

#[test]
fn onion_dial_does_not_strip_suffix() {
    let stripped_would_be = "expyuzz4wqqyqhjn";
    let host = onion_dial_host("expyuzz4wqqyqhjn.onion");
    assert_ne!(host, stripped_would_be);
}

#[test]
fn launcher_keys_follow_flag_directory() {
    let key_dir = Path::new("/srv/eddi/onion-keys");
    let root = launcher_arti_root(key_dir, "review");
    assert!(root.starts_with(key_dir));
    assert_eq!(root, PathBuf::from("/srv/eddi/onion-keys/review"));
    assert!(arti_state_dir(&root).starts_with(key_dir));
    assert!(arti_cache_dir(&root).starts_with(key_dir));
}

#[test]
fn two_launcher_processes_use_separate_arti_state_directories() {
    let key_dir = Path::new("/tmp/eddi-honesty-keys");
    let first = arti_state_dir(&launcher_arti_root(key_dir, "one"));
    let second = arti_state_dir(&launcher_arti_root(key_dir, "two"));
    assert_ne!(first, second);
}

#[test]
fn client_process_arti_root_is_unique_to_this_process() {
    let root = unique_process_arti_root("client");
    assert!(root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains(&std::process::id().to_string()));
}

#[cfg(unix)]
#[test]
fn unix_socket_permissions_are_owner_only() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().unwrap();
    let socket_path = dir.path().join("eddi.sock");
    let _listener = UnixListener::bind(&socket_path).unwrap();
    fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o777)).unwrap();

    restrict_unix_socket(&socket_path).unwrap();

    let mode = fs::metadata(&socket_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "socket must be readable and writable only by its owner");
}
