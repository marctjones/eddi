//! Per-process Arti storage directories.
//!
//! Arti's defaults put every process on the same state and cache trees
//! under the user's home directory. The launcher stores onion keys under
//! the directory named by `--key-dir` and `--nickname`. Client tools get
//! their own state directory for each process.

use anyhow::{Context, Result};
use arti_client::TorClientConfig;
use arti_client::config::TorClientConfigBuilder;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

/// Directory that holds one launcher instance's Arti files.
///
/// Matches the documented layout: `{key_dir}/{nickname}/`.
pub fn launcher_arti_root(key_dir: &Path, nickname: &str) -> PathBuf {
    key_dir.join(nickname)
}

/// Persistent Arti state directory under a process root.
pub fn arti_state_dir(root: &Path) -> PathBuf {
    root.join("state")
}

/// Arti cache directory under a process root.
pub fn arti_cache_dir(root: &Path) -> PathBuf {
    root.join("cache")
}

/// Unique Arti root for a client or diagnostic process.
///
/// The process id keeps two concurrent processes from sharing a lock.
pub fn unique_process_arti_root(label: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home)
        .join(".eddi")
        .join("arti")
        .join(format!("{label}-{}", std::process::id()))
}

/// Create a directory and, on Unix, restrict it to the owner.
pub fn restrict_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("Failed to create {}", path.display()))?;
    #[cfg(unix)]
    {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("Failed to set permissions on {}", path.display()))?;
    }
    Ok(())
}

/// Build a Tor client config whose state, cache, and keystore live under `root`.
pub fn tor_client_config_for_root(root: &Path) -> Result<TorClientConfig> {
    restrict_dir(root)?;
    let state = arti_state_dir(root);
    let cache = arti_cache_dir(root);
    restrict_dir(&state)?;
    restrict_dir(&cache)?;
    TorClientConfigBuilder::from_directories(&state, &cache)
        .build()
        .context("Failed to build Arti client configuration")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn launcher_root_follows_key_dir_and_nickname() {
        let root = launcher_arti_root(Path::new("/var/lib/eddi/keys"), "blog");
        assert_eq!(root, PathBuf::from("/var/lib/eddi/keys/blog"));
        assert_eq!(
            arti_state_dir(&root),
            PathBuf::from("/var/lib/eddi/keys/blog/state")
        );
        assert_eq!(
            arti_cache_dir(&root),
            PathBuf::from("/var/lib/eddi/keys/blog/cache")
        );
    }

    #[test]
    fn two_nicknames_get_separate_state_directories() {
        let key_dir = Path::new("/tmp/eddi-keys");
        let a = arti_state_dir(&launcher_arti_root(key_dir, "alpha"));
        let b = arti_state_dir(&launcher_arti_root(key_dir, "beta"));
        assert_ne!(a, b);
        assert!(a.starts_with(key_dir));
        assert!(b.starts_with(key_dir));
    }

    #[test]
    fn process_roots_include_the_process_id() {
        let root = unique_process_arti_root("tor-http-client");
        let name = root.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("tor-http-client-"));
        assert!(name.ends_with(&std::process::id().to_string()));
    }

    #[test]
    fn config_build_creates_state_and_cache() {
        let dir = tempdir().unwrap();
        let root = launcher_arti_root(dir.path(), "review");
        let config = tor_client_config_for_root(&root).expect("config");
        assert!(arti_state_dir(&root).is_dir());
        assert!(arti_cache_dir(&root).is_dir());
        // The built config is only used to confirm directories were created.
        let _ = config;
    }
}
