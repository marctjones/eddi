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

/// Restrict every existing directory under `path` to the owner.
fn restrict_existing_dirs(path: &Path) -> Result<()> {
    if !path.is_dir() {
        return Ok(());
    }
    restrict_dir(path)?;
    for entry in fs::read_dir(path).with_context(|| format!("Failed to read {}", path.display()))? {
        let entry = entry.with_context(|| format!("Failed to read an entry in {}", path.display()))?;
        if entry
            .file_type()
            .with_context(|| format!("Failed to inspect {}", entry.path().display()))?
            .is_dir()
        {
            restrict_existing_dirs(&entry.path())?;
        }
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
    // Import can create `state/keystore` before Arti starts. Arti refuses a
    // keystore directory that is readable by group or other.
    restrict_existing_dirs(&state)?;
    TorClientConfigBuilder::from_directories(&state, &cache)
        .build()
        .context("Failed to build Arti client configuration")
}

/// Arti state directory used before the launcher kept keys under `--key-dir`.
///
/// Matches Arti's default `${ARTI_LOCAL_DATA}` on Linux.
pub fn default_arti_state_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("arti");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join(".local").join("share").join("arti")
}

fn nickname_identity_key(state_dir: &Path, nickname: &str) -> PathBuf {
    state_dir
        .join("keystore")
        .join("hss")
        .join(nickname)
        .join("ks_hs_id.ed25519_expanded_private")
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    restrict_dir(dst)?;
    for entry in fs::read_dir(src).with_context(|| format!("Failed to read {}", src.display()))? {
        let entry = entry.with_context(|| format!("Failed to read an entry in {}", src.display()))?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let file_type = entry
            .file_type()
            .with_context(|| format!("Failed to inspect {}", src_path.display()))?;
        if file_type.is_dir() {
            copy_tree(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            if dst_path.exists() {
                continue;
            }
            fs::copy(&src_path, &dst_path).with_context(|| {
                format!(
                    "Failed to copy {} to {}",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
            #[cfg(unix)]
            {
                fs::set_permissions(&dst_path, fs::Permissions::from_mode(0o600)).with_context(
                    || format!("Failed to set permissions on {}", dst_path.display()),
                )?;
            }
        }
    }
    Ok(())
}

/// Copy a nickname's keys from `source_state` into `root` when `root` has no identity yet.
///
/// Returns true when keys were imported. Existing keys under `root` are left in place.
pub fn preserve_nickname_keys_from(
    source_state: &Path,
    root: &Path,
    nickname: &str,
) -> Result<bool> {
    let dest_state = arti_state_dir(root);
    if nickname_identity_key(&dest_state, nickname).is_file() {
        return Ok(false);
    }

    let source_keys = source_state.join("keystore").join("hss").join(nickname);
    if !nickname_identity_key(source_state, nickname).is_file() {
        return Ok(false);
    }

    restrict_dir(root)?;
    restrict_dir(&dest_state)?;
    copy_tree(
        &source_keys,
        &dest_state.join("keystore").join("hss").join(nickname),
    )?;
    restrict_existing_dirs(&dest_state)?;

    let source_hss = source_state.join("hss").join(nickname);
    if source_hss.is_dir() {
        copy_tree(&source_hss, &dest_state.join("hss").join(nickname))?;
    }
    restrict_existing_dirs(&dest_state)?;

    Ok(true)
}

/// Import this nickname's keys from Arti's previous default state directory.
///
/// An install that ran before the launcher pointed Arti at `{key_dir}/{nickname}`
/// stored the onion identity in the default keystore. Copy those keys before
/// Arti would otherwise generate a new identity.
pub fn preserve_existing_nickname_keys(root: &Path, nickname: &str) -> Result<bool> {
    preserve_nickname_keys_from(&default_arti_state_dir(), root, nickname)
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

    fn write_identity(state_dir: &Path, nickname: &str, contents: &[u8]) {
        let key_dir = state_dir.join("keystore").join("hss").join(nickname);
        fs::create_dir_all(&key_dir).unwrap();
        fs::write(key_dir.join("ks_hs_id.ed25519_expanded_private"), contents).unwrap();
    }

    #[test]
    fn existing_nickname_keys_are_copied_into_the_new_root() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("old-state");
        let root = launcher_arti_root(dir.path(), "blog");
        write_identity(&source, "blog", b"old-identity");
        fs::create_dir_all(source.join("hss").join("blog")).unwrap();
        fs::write(source.join("hss").join("blog").join("ipts.json"), b"{}").unwrap();

        let imported = preserve_nickname_keys_from(&source, &root, "blog").unwrap();
        assert!(imported);
        let copied = fs::read(nickname_identity_key(&arti_state_dir(&root), "blog")).unwrap();
        assert_eq!(copied, b"old-identity");
        assert!(arti_state_dir(&root)
            .join("hss")
            .join("blog")
            .join("ipts.json")
            .is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let keystore = arti_state_dir(&root).join("keystore");
            let mode = fs::metadata(&keystore).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
    }

    #[test]
    fn existing_keys_under_the_new_root_are_not_replaced() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("old-state");
        let root = launcher_arti_root(dir.path(), "blog");
        write_identity(&source, "blog", b"old-identity");
        write_identity(&arti_state_dir(&root), "blog", b"current-identity");

        let imported = preserve_nickname_keys_from(&source, &root, "blog").unwrap();
        assert!(!imported);
        let kept = fs::read(nickname_identity_key(&arti_state_dir(&root), "blog")).unwrap();
        assert_eq!(kept, b"current-identity");
    }

    #[test]
    fn missing_previous_keys_are_not_invented() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("old-state");
        let root = launcher_arti_root(dir.path(), "blog");
        fs::create_dir_all(&source).unwrap();

        let imported = preserve_nickname_keys_from(&source, &root, "blog").unwrap();
        assert!(!imported);
        assert!(!nickname_identity_key(&arti_state_dir(&root), "blog").exists());
    }
}
