use crate::error::{Error, Result};
use crate::identity::restrict_file;
use crate::PeerId;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const CONTACTS_FILE: &str = "contacts.json";

/// Stored pairing record used to reconnect without a new invite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    peer_id: PeerId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    onion: Option<String>,
}

impl Contact {
    pub(crate) fn new(peer_id: PeerId, relay_url: Option<String>, onion: Option<String>) -> Self {
        Self {
            peer_id,
            relay_url,
            onion: onion.and_then(|value| crate::onion::normalize_onion(&value)),
        }
    }

    pub fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    pub fn relay_url(&self) -> Option<&str> {
        self.relay_url.as_deref()
    }

    pub fn onion(&self) -> Option<&str> {
        self.onion.as_deref()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct ContactFile {
    contacts: Vec<Contact>,
}

pub(crate) fn contacts_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CONTACTS_FILE)
}

pub(crate) fn load_contacts(data_dir: &Path) -> Result<Vec<Contact>> {
    let path = contacts_path(data_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|err| Error::Storage(err.to_string()))?;
    let file: ContactFile =
        serde_json::from_str(&text).map_err(|err| Error::Storage(err.to_string()))?;
    Ok(file.contacts)
}

pub(crate) fn save_contacts(data_dir: &Path, contacts: &[Contact]) -> Result<()> {
    let path = contacts_path(data_dir);
    let file = ContactFile {
        contacts: contacts.to_vec(),
    };
    let text =
        serde_json::to_string_pretty(&file).map_err(|err| Error::Storage(err.to_string()))?;
    fs::write(&path, text).map_err(|err| Error::Storage(err.to_string()))?;
    restrict_file(&path)?;
    Ok(())
}

pub(crate) fn upsert_contact(contacts: &mut Vec<Contact>, mut contact: Contact) {
    if let Some(existing) = contacts
        .iter_mut()
        .find(|item| item.peer_id() == contact.peer_id())
    {
        if contact.relay_url.is_none() {
            contact.relay_url = existing.relay_url.clone();
        }
        if contact.onion.is_none() {
            contact.onion = existing.onion.clone();
        }
        *existing = contact;
    } else {
        contacts.push(contact);
    }
}
