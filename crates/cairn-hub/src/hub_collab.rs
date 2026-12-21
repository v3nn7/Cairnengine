//! Collaboration session bookmark storage and editor launch helpers for Cairn Hub.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

/// A saved multi-user collaboration session bookmark shown in Cairn Hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollabBookmark {
    /// User-facing bookmark label.
    pub label: String,
    /// Server socket address in `host:port` or `[ipv6]:port` form.
    pub server_addr: String,
    /// Collaboration room identifier.
    pub room_id: String,
    /// Display name used when joining the session.
    pub display_name: String,
    /// Unix timestamp (seconds) when this bookmark was last joined.
    #[serde(default)]
    pub last_joined_epoch: u64,
}

impl CollabBookmark {
    /// Creates a new collaboration bookmark.
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        server_addr: impl Into<String>,
        room_id: impl Into<String>,
        display_name: impl Into<String>,
        last_joined_epoch: u64,
    ) -> Self {
        Self {
            label: label.into(),
            server_addr: server_addr.into(),
            room_id: room_id.into(),
            display_name: display_name.into(),
            last_joined_epoch,
        }
    }

    /// Builds the `cairn-editor` CLI arguments for joining this bookmarked session.
    #[must_use]
    pub fn to_editor_args(&self) -> Vec<String> {
        build_editor_collab_args(&self.server_addr, &self.room_id, &self.display_name)
    }
}

/// Persisted store of collaboration session bookmarks for Cairn Hub.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollabSessionStore {
    /// Saved collaboration session bookmarks.
    #[serde(default)]
    pub bookmarks: Vec<CollabBookmark>,
}

impl CollabSessionStore {
    /// Returns the default on-disk location for the hub collab session store JSON.
    #[must_use]
    pub fn default_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg)
                .join("cairn-engine")
                .join("collab_sessions.json");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home)
                .join(".config")
                .join("cairn-engine")
                .join("collab_sessions.json");
        }
        PathBuf::from(".cairn_collab_sessions.json")
    }

    /// Loads a [`CollabSessionStore`] from `path`.
    ///
    /// Returns an empty default store when the file does not exist yet.
    /// Returns an error if the file exists but cannot be read or contains invalid JSON.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("Failed to read collab session store: {}", path.display())
                });
            }
        };
        serde_json::from_str(&raw).with_context(|| {
            format!(
                "Failed to parse collab session store JSON: {}",
                path.display()
            )
        })
    }

    /// Atomically persists the store to `path` using [`cairn_base::atomic_write`].
    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)
            .context("Failed to serialize collab session store to JSON")?;
        cairn_base::atomic_write(path, json.as_bytes())
    }

    /// Adds a new bookmark or updates an existing bookmark with the same `label` in place.
    pub fn add_or_update(&mut self, bookmark: CollabBookmark) {
        if let Some(existing) = self
            .bookmarks
            .iter_mut()
            .find(|b| b.label == bookmark.label)
        {
            *existing = bookmark;
        } else {
            self.bookmarks.push(bookmark);
        }
    }

    /// Removes all bookmarks matching `label`.
    ///
    /// Returns `true` if at least one bookmark was removed.
    pub fn remove(&mut self, label: &str) -> bool {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.label != label);
        self.bookmarks.len() < before
    }

    /// Returns a reference to the bookmark matching `label`, if present.
    #[must_use]
    pub fn get(&self, label: &str) -> Option<&CollabBookmark> {
        self.bookmarks.iter().find(|b| b.label == label)
    }

    /// Returns `true` if there are no saved bookmarks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bookmarks.is_empty()
    }

    /// Returns the number of saved bookmarks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bookmarks.len()
    }
}

/// Validates a collaboration server address in `host:port` or `[ipv6]:port` form.
///
/// Returns `Ok((host, port))` when the host is a valid hostname or IP address and the
/// port is in `1..=65535`.
pub fn validate_server_addr(addr: &str) -> std::result::Result<(String, u16), String> {
    let trimmed = addr.trim();
    if trimmed.is_empty() {
        return Err("Server address must not be empty".to_owned());
    }

    if let Some(after_open) = trimmed.strip_prefix('[') {
        let Some((host, port_str)) = after_open.split_once("]:") else {
            return Err(format!(
                "Invalid IPv6 server address '{trimmed}': expected [ipv6]:port"
            ));
        };
        if host.parse::<Ipv6Addr>().is_err() {
            return Err(format!("Invalid IPv6 host '{host}' in server address"));
        }
        let port = parse_port(port_str)?;
        return Ok((host.to_owned(), port));
    }

    let Some((host, port_str)) = trimmed.split_once(':') else {
        return Err(format!(
            "Invalid server address '{trimmed}': missing ':port'"
        ));
    };

    if host.contains(':') {
        return Err(format!(
            "Invalid server address '{trimmed}': wrap IPv6 addresses in brackets like [::1]:7878"
        ));
    }

    validate_host(host)?;
    let port = parse_port(port_str)?;
    Ok((host.to_owned(), port))
}

fn validate_host(host: &str) -> std::result::Result<(), String> {
    if host.is_empty() {
        return Err("Server host must not be empty".to_owned());
    }
    if host.len() > 253 {
        return Err("Server host exceeds maximum length of 253 characters".to_owned());
    }
    if host.starts_with('.') || host.ends_with('.') {
        return Err(format!("Invalid host '{host}': leading or trailing dot"));
    }

    // Reject malformed all-numeric dotted strings (e.g. `999.999.999.999` or `127.0.1`)
    // instead of letting them pass as DNS labels.
    let all_numeric_labels = host
        .split('.')
        .all(|label| !label.is_empty() && label.bytes().all(|b| b.is_ascii_digit()));
    if all_numeric_labels {
        if host.parse::<Ipv4Addr>().is_ok() {
            return Ok(());
        }
        return Err(format!("Invalid IPv4 address '{host}'"));
    }

    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("Invalid host '{host}': invalid label length"));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(format!(
                "Invalid host '{host}': label '{label}' must not start or end with '-'"
            ));
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!(
                "Invalid host '{host}': contains unsupported characters"
            ));
        }
    }

    Ok(())
}

fn parse_port(port_str: &str) -> std::result::Result<u16, String> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid port '{port_str}': expected numeric port 1..=65535"
        ));
    }
    let port = port_str
        .parse::<u16>()
        .map_err(|_| format!("Invalid port '{port_str}': must be in 1..=65535"))?;
    if port == 0 {
        return Err("Invalid port '0': port must be between 1 and 65535".to_owned());
    }
    Ok(port)
}

/// Builds CLI arguments passed to `cairn-editor` to join a collaboration session.
///
/// Emits `--collab`, `--collab-room`, and `--collab-name` flags matching the editor's
/// CLI parser. Returns an empty `Vec` if `server_addr` is empty or whitespace-only,
/// and omits `--collab-room` / `--collab-name` when their respective values are empty.
#[must_use]
pub fn build_editor_collab_args(
    server_addr: &str,
    room_id: &str,
    display_name: &str,
) -> Vec<String> {
    let addr = server_addr.trim();
    if addr.is_empty() {
        return Vec::new();
    }

    let mut args = vec!["--collab".to_owned(), addr.to_owned()];

    let room = room_id.trim();
    if !room.is_empty() {
        args.push("--collab-room".to_owned());
        args.push(room.to_owned());
    }

    let name = display_name.trim();
    if !name.is_empty() {
        args.push("--collab-name".to_owned());
        args.push(name.to_owned());
    }

    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cairn_hub_collab_test_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn validate_server_addr_accepts_valid_addresses() {
        assert_eq!(
            validate_server_addr("127.0.0.1:7878"),
            Ok(("127.0.0.1".to_owned(), 7878))
        );
        assert_eq!(
            validate_server_addr("  localhost:7000  "),
            Ok(("localhost".to_owned(), 7000))
        );
        assert_eq!(
            validate_server_addr("collab.cairn.dev:443"),
            Ok(("collab.cairn.dev".to_owned(), 443))
        );
        assert_eq!(
            validate_server_addr("[::1]:7878"),
            Ok(("::1".to_owned(), 7878))
        );
        assert_eq!(
            validate_server_addr("[2001:db8::1]:65535"),
            Ok(("2001:db8::1".to_owned(), 65535))
        );
    }

    #[test]
    fn validate_server_addr_rejects_invalid_addresses() {
        for bad in [
            "",
            "   ",
            "127.0.0.1",
            ":7878",
            "127.0.0.1:",
            "127.0.0.1:0",
            "127.0.0.1:65536",
            "127.0.0.1:abc",
            "127.0.0.1:+7878",
            "999.999.999.999:7878",
            "127.0.1:7878",
            "bad host:7878",
            "http://127.0.0.1:7878",
            ".example.com:7878",
            "example.com.:7878",
            "-bad.example.com:7878",
            "::1:7878",
            "[::1",
            "[not-an-ip]:7878",
            "[::1]:0",
        ] {
            assert!(
                validate_server_addr(bad).is_err(),
                "expected invalid server address: {bad}"
            );
        }
    }

    #[test]
    fn build_editor_collab_args_formats_flags_correctly() {
        assert_eq!(
            build_editor_collab_args("127.0.0.1:7878", "level-01", "Alice"),
            vec![
                "--collab",
                "127.0.0.1:7878",
                "--collab-room",
                "level-01",
                "--collab-name",
                "Alice",
            ]
        );

        assert_eq!(
            build_editor_collab_args("  localhost:9000 ", "  main  ", "  Bob  "),
            vec![
                "--collab",
                "localhost:9000",
                "--collab-room",
                "main",
                "--collab-name",
                "Bob",
            ]
        );

        assert_eq!(
            build_editor_collab_args("127.0.0.1:7878", "", "Alice"),
            vec!["--collab", "127.0.0.1:7878", "--collab-name", "Alice"]
        );

        assert_eq!(
            build_editor_collab_args("127.0.0.1:7878", "level-01", "   "),
            vec!["--collab", "127.0.0.1:7878", "--collab-room", "level-01"]
        );

        assert!(build_editor_collab_args("   ", "level-01", "Alice").is_empty());

        let bookmark = CollabBookmark::new("Studio", "10.0.0.5:7878", "art-room", "Eve", 12345);
        assert_eq!(
            bookmark.to_editor_args(),
            vec![
                "--collab",
                "10.0.0.5:7878",
                "--collab-room",
                "art-room",
                "--collab-name",
                "Eve",
            ]
        );
    }

    #[test]
    fn serde_round_trip_and_store_operations() {
        let mut store = CollabSessionStore::default();
        assert!(store.is_empty());

        store.add_or_update(CollabBookmark::new(
            "Studio Main",
            "127.0.0.1:7878",
            "world-01",
            "Alice",
            1_700_000_000,
        ));
        store.add_or_update(CollabBookmark::new(
            "Staging",
            "staging.cairn.dev:7878",
            "qa-room",
            "Bob",
            1_700_000_100,
        ));
        assert_eq!(store.len(), 2);

        // Updating an existing label replaces it in place.
        store.add_or_update(CollabBookmark::new(
            "Studio Main",
            "192.168.1.42:7878",
            "world-02",
            "Alice",
            1_700_000_200,
        ));
        assert_eq!(store.len(), 2);
        assert_eq!(
            store.get("Studio Main").unwrap().server_addr,
            "192.168.1.42:7878"
        );
        assert_eq!(
            store.get("Studio Main").unwrap().last_joined_epoch,
            1_700_000_200
        );

        // JSON round-trip.
        let json = serde_json::to_string_pretty(&store).unwrap();
        let decoded: CollabSessionStore = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, store);

        // Disk save and load round-trip.
        let dir = temp_test_dir("roundtrip");
        let path = dir.join("collab_sessions.json");
        store.save(&path).unwrap();
        let loaded = CollabSessionStore::load(&path).unwrap();
        assert_eq!(loaded, store);

        // Removing existing vs missing bookmark.
        assert!(store.remove("Staging"));
        assert!(!store.remove("Staging"));
        assert_eq!(store.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_returns_default_and_corrupt_returns_error() {
        let dir = temp_test_dir("missing_corrupt");
        let missing = dir.join("does_not_exist.json");
        let empty = CollabSessionStore::load(&missing).unwrap();
        assert!(empty.is_empty());

        let corrupt = dir.join("corrupt.json");
        cairn_base::atomic_write(&corrupt, b"{ invalid json").unwrap();
        let err = CollabSessionStore::load(&corrupt).unwrap_err();
        assert!(err.to_string().contains("parse collab session store JSON"));

        // Deserializing bookmark without `last_joined_epoch` defaults it to 0.
        let minimal = r#"{"bookmarks":[{"label":"Dev","server_addr":"127.0.0.1:7878","room_id":"r1","display_name":"U"}]}"#;
        let parsed: CollabSessionStore = serde_json::from_str(minimal).unwrap();
        assert_eq!(parsed.bookmarks.len(), 1);
        assert_eq!(parsed.bookmarks[0].last_joined_epoch, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
