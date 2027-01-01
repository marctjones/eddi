use crate::error::{Error, Result};
use eddi_p2p::PeerId;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const HISTORY_FILE: &str = "messages.json";

/// One stored messenger record. History belongs to the messenger, not the library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredMessage {
    pub id: String,
    pub peer: PeerId,
    pub direction: Direction,
    pub text: String,
    pub sent_at: u64,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Out,
    In,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Out => "out",
            Self::In => "in",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Delivered,
    Received,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Delivered => "delivered",
            Self::Received => "received",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct HistoryFile {
    messages: Vec<StoredMessage>,
}

pub fn history_path(data_dir: &Path) -> PathBuf {
    data_dir.join(HISTORY_FILE)
}

pub fn load(data_dir: &Path) -> Result<Vec<StoredMessage>> {
    let path = history_path(data_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|err| Error::Storage(err.to_string()))?;
    let file: HistoryFile =
        serde_json::from_str(&text).map_err(|err| Error::Storage(err.to_string()))?;
    Ok(file.messages)
}

pub fn save(data_dir: &Path, messages: &[StoredMessage]) -> Result<()> {
    fs::create_dir_all(data_dir).map_err(|err| Error::Storage(err.to_string()))?;
    let path = history_path(data_dir);
    let tmp = data_dir.join("messages.json.tmp");
    let file = HistoryFile {
        messages: messages.to_vec(),
    };
    let text =
        serde_json::to_string_pretty(&file).map_err(|err| Error::Storage(err.to_string()))?;
    fs::write(&tmp, text).map_err(|err| Error::Storage(err.to_string()))?;
    restrict_file(&tmp)?;
    fs::rename(&tmp, &path).map_err(|err| Error::Storage(err.to_string()))?;
    restrict_file(&path)?;
    Ok(())
}

fn restrict_file(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|err| Error::Storage(err.to_string()))?;
    }
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn history_round_trips_and_restricts_the_file() {
        let dir = TempDir::new().unwrap();
        let peer = PeerId::from_bytes([3; 32]);
        let message = StoredMessage {
            id: "1".into(),
            peer,
            direction: Direction::In,
            text: "hello".into(),
            sent_at: 9,
            status: Status::Received,
        };
        save(dir.path(), &[message.clone()]).unwrap();
        assert_eq!(load(dir.path()).unwrap(), vec![message]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(history_path(dir.path()))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
