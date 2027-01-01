//! eddi - Secure, self-contained application launcher for Tor hidden services
//!
//! This library provides utilities for managing web application processes
//! bound to Unix Domain Sockets and exposing them via Arti onion services.

pub mod arti;
pub mod onion;
pub mod process;
pub mod msgserver;

pub use arti::{
    arti_cache_dir, arti_state_dir, default_arti_state_dir, launcher_arti_root,
    preserve_existing_nickname_keys, preserve_nickname_keys_from, tor_client_config_for_root,
    unique_process_arti_root,
};
pub use onion::onion_dial_host;
pub use process::{restrict_unix_socket, ChildProcessManager, ProcessConfig};
