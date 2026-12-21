//! Servers the desktop opens next to its local libraries (DEP-03, ADR 0059).
//! A server opens in a window of its own with the server's web UI: its
//! name and host in the title, no native capability, navigation limited to
//! the server's origin, and nothing passed between it and the local
//! libraries.

use imgstow_server::probe::ServerAddress;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Longest server name in characters.
const MAX_NAME: usize = 60;
/// More servers than a family needs; keeps the file small.
const MAX_SERVERS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServer {
    pub id: String,
    pub name: String,
    /// `https://host[:port]` (or `http://` on this machine).
    pub address: String,
}

/// The saved servers, in `servers.json` of the app data directory.
pub struct ServerList {
    path: PathBuf,
    servers: Mutex<Vec<SavedServer>>,
}

impl ServerList {
    /// Reads the list; a missing or unreadable file is an empty list, and
    /// entries with an invalid address are left out.
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("servers.json");
        let servers = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<SavedServer>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| ServerAddress::parse(&s.address).is_ok())
            .take(MAX_SERVERS)
            .collect();
        Self {
            path,
            servers: Mutex::new(servers),
        }
    }

    pub fn all(&self) -> Vec<SavedServer> {
        self.servers.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<SavedServer> {
        self.all().into_iter().find(|s| s.id == id)
    }

    /// Checks name and address before the server is asked anything.
    pub fn validate(&self, name: &str, address: &str) -> Result<(String, ServerAddress), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(format!("give the server a name of 1 to {MAX_NAME} characters"));
        }
        let address = ServerAddress::parse(address)?;
        let servers = self.all();
        if servers.iter().any(|s| s.address == address.origin()) {
            return Err(format!("{address} is already in the list"));
        }
        if servers.len() >= MAX_SERVERS {
            return Err(format!("at most {MAX_SERVERS} servers"));
        }
        Ok((name.to_owned(), address))
    }

    pub fn add(&self, id: String, name: String, address: &ServerAddress) -> Result<SavedServer, String> {
        let server = SavedServer {
            id,
            name,
            address: address.origin().to_owned(),
        };
        let mut servers = self
            .servers
            .lock()
            .map_err(|_| "the server list is unavailable".to_owned())?;
        if servers.iter().any(|s| s.address == server.address) {
            return Err(format!("{address} is already in the list"));
        }
        servers.push(server.clone());
        save(&self.path, &servers)?;
        Ok(server)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut servers = self
            .servers
            .lock()
            .map_err(|_| "the server list is unavailable".to_owned())?;
        servers.retain(|s| s.id != id);
        save(&self.path, &servers)
    }
}

/// Writes the list through a temporary file, so a crash leaves the old one.
fn save(path: &Path, servers: &[SavedServer]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(servers).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json)
        .and_then(|()| std::fs::rename(&temp, path))
        .map_err(|e| format!("cannot save the server list: {e}"))
}

/// The window label of a server.
pub fn window_label(id: &str) -> String {
    format!("server-{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_saved_checked_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let list = ServerList::load(dir.path());
        assert!(list.all().is_empty());

        let (name, address) = list.validate("  Family ", "https://Photos.Example/").unwrap();
        assert_eq!(name, "Family");
        let saved = list.add("a1".into(), name, &address).unwrap();
        assert_eq!(saved.address, "https://photos.example");

        assert!(list.validate("Again", "https://photos.example").is_err(), "duplicate");
        assert!(list.validate("", "https://other.example").is_err(), "empty name");
        assert!(
            list.validate(&"x".repeat(61), "https://other.example").is_err(),
            "long name"
        );
        assert!(
            list.validate("LAN", "http://192.168.1.5:8787").is_err(),
            "plain http to another machine"
        );

        // Read back from disk; a broken entry is left out.
        let reloaded = ServerList::load(dir.path());
        assert_eq!(reloaded.all(), vec![saved.clone()]);
        let mut raw: Vec<SavedServer> =
            serde_json::from_slice(&std::fs::read(dir.path().join("servers.json")).unwrap()).unwrap();
        raw.push(SavedServer {
            id: "bad".into(),
            name: "Bad".into(),
            address: "http://192.168.1.5".into(),
        });
        std::fs::write(dir.path().join("servers.json"), serde_json::to_vec(&raw).unwrap()).unwrap();
        assert_eq!(ServerList::load(dir.path()).all(), vec![saved]);

        reloaded.remove("a1").unwrap();
        assert!(ServerList::load(dir.path()).all().is_empty());
        assert_eq!(window_label("a1"), "server-a1");
    }
}
