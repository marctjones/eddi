use crate::error::{Error, Result};
use crate::PeerId;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const IDENTITY_FILE: &str = "identity.key";
const APP_ID_FILE: &str = "app-id";

/// Persistent Ed25519 identity for one application data directory.
#[derive(Clone)]
pub(crate) struct Identity {
    secret: [u8; 32],
    peer_id: PeerId,
}

impl Identity {
    pub(crate) fn load_or_create(data_dir: &Path, app_id: &str) -> Result<Self> {
        fs::create_dir_all(data_dir).map_err(|err| Error::Storage(err.to_string()))?;
        restrict_dir(data_dir)?;
        write_or_check_app_id(data_dir, app_id)?;

        let path = data_dir.join(IDENTITY_FILE);
        if path.exists() {
            load_secret(&path)
        } else {
            let secret: [u8; 32] = rand::random();
            match write_secret(&path, &secret) {
                Ok(()) => Ok(Self::from_secret(secret)),
                Err(err) if path.exists() => load_secret(&path).map_err(|_| err),
                Err(err) => Err(err),
            }
        }
    }

    fn from_secret(secret: [u8; 32]) -> Self {
        let public = ed25519_public(&secret);
        Self {
            secret,
            peer_id: PeerId::from_bytes(public),
        }
    }

    pub(crate) fn secret_bytes(&self) -> [u8; 32] {
        self.secret
    }

    pub(crate) fn peer_id(&self) -> PeerId {
        self.peer_id
    }
}

fn ed25519_public(secret: &[u8; 32]) -> [u8; 32] {
    let key = iroh::SecretKey::from_bytes(secret);
    *key.public().as_bytes()
}

fn write_or_check_app_id(data_dir: &Path, app_id: &str) -> Result<()> {
    let path = data_dir.join(APP_ID_FILE);
    if path.exists() {
        let stored = fs::read_to_string(&path).map_err(|err| Error::Storage(err.to_string()))?;
        if stored.trim() != app_id {
            return Err(Error::Storage(format!(
                "data directory belongs to application id {}",
                stored.trim()
            )));
        }
        Ok(())
    } else {
        fs::write(&path, app_id).map_err(|err| Error::Storage(err.to_string()))?;
        restrict_file(&path)?;
        Ok(())
    }
}

fn load_secret(path: &Path) -> Result<Identity> {
    let bytes = fs::read(path).map_err(|err| Error::Storage(err.to_string()))?;
    let secret: [u8; 32] = bytes
        .try_into()
        .map_err(|_| Error::Storage("identity.key must contain a 32-byte Ed25519 secret".into()))?;
    restrict_file(path)?;
    let _ = fs::remove_file(path.with_extension("key.tmp"));
    Ok(Identity::from_secret(secret))
}

fn write_secret(path: &Path, secret: &[u8; 32]) -> Result<()> {
    let tmp = path.with_extension("key.tmp");
    let _ = fs::remove_file(&tmp);

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&tmp)
        .map_err(|err| Error::Storage(err.to_string()))?;
    file.write_all(secret)
        .map_err(|err| Error::Storage(err.to_string()))?;
    file.sync_all()
        .map_err(|err| Error::Storage(err.to_string()))?;
    restrict_file(&tmp)?;
    drop(file);

    fs::hard_link(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        Error::Storage(err.to_string())
    })?;
    let _ = fs::remove_file(&tmp);
    restrict_file(path)?;
    sync_parent(path)?;
    Ok(())
}

fn sync_parent(path: &Path) -> Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let dir = fs::File::open(parent).map_err(|err| Error::Storage(err.to_string()))?;
    dir.sync_all()
        .map_err(|err| Error::Storage(err.to_string()))?;
    Ok(())
}

pub(crate) fn restrict_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|err| Error::Storage(err.to_string()))?;
    }
    let _ = path;
    Ok(())
}

pub(crate) fn restrict_file(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|err| Error::Storage(err.to_string()))?;
    }
    let _ = path;
    Ok(())
}
