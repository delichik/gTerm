//! TOML configuration persistence with damaged-file backup recovery.
//!
//! Global preferences live in `config.toml`. Saved sessions, keys, proxies,
//! and Quick Connect history live in sibling files/directories (`sessions/`,
//! `keys/`, `proxies/`, `quick_connect_history.toml`) and are merged into the
//! in-memory [`ConfigDocument`] on load.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::keys::KeyCatalog;
use crate::proxies::{ProxyCatalog, ProxyCatalogError, PROXIES_DIR_NAME};
use crate::quick_connect::parse_quick_connect;
use crate::schema::{
    AuthProfile, ConfigDocument, ConfigSchemaError, ConfigWarning, FolderProfile, ProxyProfile,
    QuickConnectEntry,
};
use crate::sessions::SessionTreeStore;
use serde::{Deserialize, Serialize};
use yshell_ssh::{normalize_host_key_fingerprint, HostKeyFingerprint, KnownHostId, KnownHosts};

const CONFIG_FILE_NAME: &str = "config.toml";
const KNOWN_HOSTS_FILE_NAME: &str = "known_hosts.toml";
const QUICK_CONNECT_HISTORY_FILE_NAME: &str = "quick_connect_history.toml";

/// File-backed configuration store rooted at the YShell config directory.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    root: PathBuf,
}

/// Result of loading a configuration document.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadOutcome {
    pub document: ConfigDocument,
    pub recovered_from_backup: Option<PathBuf>,
}

impl ConfigStore {
    /// Creates a store rooted at a configuration directory.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Returns the root configuration directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the canonical configuration file path.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.root.join(CONFIG_FILE_NAME)
    }

    /// Directory that holds user color-theme TOML files.
    #[must_use]
    pub fn themes_dir(&self) -> PathBuf {
        self.root.join(crate::themes::THEMES_DIR_NAME)
    }

    /// Directory that holds the Xshell-style session tree.
    #[must_use]
    pub fn sessions_dir(&self) -> PathBuf {
        self.root.join(crate::sessions::SESSIONS_DIR_NAME)
    }

    /// Directory that holds managed key metadata files.
    #[must_use]
    pub fn keys_dir(&self) -> PathBuf {
        self.root.join(crate::keys::KEYS_DIR_NAME)
    }

    /// Directory that holds managed proxy profile files.
    #[must_use]
    pub fn proxies_dir(&self) -> PathBuf {
        self.root.join(PROXIES_DIR_NAME)
    }

    /// File holding persisted Quick Connect history.
    #[must_use]
    pub fn quick_connect_history_file(&self) -> PathBuf {
        self.root.join(QUICK_CONNECT_HISTORY_FILE_NAME)
    }

    /// Session-tree helper rooted at this config directory.
    #[must_use]
    pub fn session_tree(&self) -> SessionTreeStore {
        SessionTreeStore::new(&self.root)
    }

    #[must_use]
    pub fn known_hosts_file(&self) -> PathBuf {
        self.root.join(KNOWN_HOSTS_FILE_NAME)
    }

    /// Loads the document, creating a default file when missing.
    ///
    /// If the existing TOML is unreadable or invalid, it is renamed to a
    /// timestamped `.bak` file and replaced with a default document.
    pub fn load_or_recover(&self) -> Result<LoadOutcome, ConfigStoreError> {
        self.load_or_recover_with_warnings()
            .map(|(outcome, _)| outcome)
    }

    /// Loads the document and returns non-fatal warnings found while loading.
    ///
    /// Warnings cover invalid Quick Connect targets and invalid theme
    /// values that were dropped or cleared by [`ConfigDocument::sanitize`].
    /// Session/key/proxy/history storage notices are recorded as
    /// [`ConfigWarning::StorageNotice`].
    pub fn load_or_recover_with_warnings(
        &self,
    ) -> Result<(LoadOutcome, Vec<ConfigWarning>), ConfigStoreError> {
        fs::create_dir_all(&self.root)?;
        let path = self.config_file();
        if !path.exists() {
            let mut document = ConfigDocument::default();
            self.save(&document)?;
            let mut warnings = Vec::new();
            self.attach_external_stores(&mut document, &mut warnings)?;
            let outcome = LoadOutcome {
                document,
                recovered_from_backup: None,
            };
            return Ok((outcome, warnings));
        }

        let input = fs::read_to_string(&path);
        match input {
            Ok(input) => match ConfigDocument::from_toml_str_with_warnings(&input) {
                Ok((mut document, mut warnings)) => {
                    self.attach_external_stores(&mut document, &mut warnings)?;
                    let outcome = LoadOutcome {
                        document,
                        recovered_from_backup: None,
                    };
                    Ok((outcome, warnings))
                }
                Err(error) => {
                    let (mut outcome, mut warnings) =
                        self.backup_and_reset(path, ConfigStoreError::Schema(error))?;
                    self.attach_external_stores(&mut outcome.document, &mut warnings)?;
                    Ok((outcome, warnings))
                }
            },
            Err(error) => {
                let (mut outcome, mut warnings) =
                    self.backup_and_reset(path, ConfigStoreError::Io(error))?;
                self.attach_external_stores(&mut outcome.document, &mut warnings)?;
                Ok((outcome, warnings))
            }
        }
    }

    /// Saves global preferences atomically. Session folders, keys, proxies, and
    /// Quick Connect history are written to their own stores.
    pub fn save(&self, document: &ConfigDocument) -> Result<(), ConfigStoreError> {
        fs::create_dir_all(&self.root)?;
        let path = self.config_file();
        let tmp_path = path.with_extension("toml.tmp");
        let toml = document.to_toml_string()?;
        fs::write(&tmp_path, toml)?;
        fs::rename(tmp_path, path)?;
        Ok(())
    }

    /// Persists the full managed proxy map into `{config_dir}/proxies/*.toml`.
    pub fn save_proxies(
        &self,
        proxies: &BTreeMap<String, ProxyProfile>,
    ) -> Result<(), ConfigStoreError> {
        let mut catalog = ProxyCatalog::new(self.proxies_dir());
        catalog.replace_from_map(proxies.clone());
        catalog.write_all().map_err(ConfigStoreError::ProxyCatalog)
    }

    /// Persists Quick Connect history into `{config_dir}/quick_connect_history.toml`.
    pub fn save_quick_connect_history(
        &self,
        history: &[QuickConnectEntry],
    ) -> Result<(), ConfigStoreError> {
        fs::create_dir_all(&self.root)?;
        let path = self.quick_connect_history_file();
        let tmp_path = path.with_extension("toml.tmp");
        let doc = QuickConnectHistoryFile {
            history: history.to_vec(),
        };
        let toml = toml::to_string_pretty(&doc)?;
        fs::write(&tmp_path, toml)?;
        fs::rename(tmp_path, path)?;
        Ok(())
    }

    /// Saves globals plus the session tree, keys, proxies, and Quick Connect history (tests/fixtures).
    pub fn save_all(&self, document: &ConfigDocument) -> Result<(), ConfigStoreError> {
        self.save(document)?;
        let mut folders = document.folders.clone();
        if !document.auth_profiles.is_empty() {
            inline_auth_profiles_into_tree(&mut folders, &document.auth_profiles);
        }
        self.session_tree()
            .write_tree(&folders)
            .map_err(ConfigStoreError::SessionTree)?;
        let mut catalog = KeyCatalog::new(self.keys_dir());
        catalog.replace_from_vec(document.keys.clone());
        catalog.write_all().map_err(ConfigStoreError::KeyCatalog)?;
        self.save_proxies(&document.proxy_profiles)?;
        if !document.quick_connect.history.is_empty() || self.quick_connect_history_file().exists()
        {
            self.save_quick_connect_history(&document.quick_connect.history)?;
        }
        Ok(())
    }

    /// Merges `sessions/`, `keys/`, `proxies/`, and `quick_connect_history.toml`
    /// into `document`, migrating legacy inline data from `config.toml`.
    fn attach_external_stores(
        &self,
        document: &mut ConfigDocument,
        warnings: &mut Vec<ConfigWarning>,
    ) -> Result<(), ConfigStoreError> {
        let session_store = self.session_tree();
        let (disk_folders, session_notices) = session_store.load();
        for notice in session_notices {
            warnings.push(ConfigWarning::StorageNotice { message: notice });
        }

        let legacy_folders = std::mem::take(&mut document.folders);
        let mut migrated = false;
        if disk_folders.is_empty() && !legacy_folders.is_empty() {
            session_store
                .write_tree(&legacy_folders)
                .map_err(ConfigStoreError::SessionTree)?;
            let (rewritten, rewrite_notices) = session_store.load();
            for notice in rewrite_notices {
                warnings.push(ConfigWarning::StorageNotice { message: notice });
            }
            document.folders = rewritten;
            migrated = true;
            warnings.push(ConfigWarning::StorageNotice {
                message: "migrated inline session folders from config.toml into sessions/"
                    .to_owned(),
            });
        } else {
            document.folders = disk_folders;
            if !legacy_folders.is_empty() {
                migrated = true;
                warnings.push(ConfigWarning::StorageNotice {
                    message: "dropped legacy inline session folders from config.toml because sessions/ already exists"
                        .to_owned(),
                });
            }
        }

        // Migrate legacy `[auth_profiles.*]` from config.toml into each session/folder TOML.
        let legacy_auth_profiles = std::mem::take(&mut document.auth_profiles);
        if !legacy_auth_profiles.is_empty() {
            let auth_migrated =
                inline_auth_profiles_into_tree(&mut document.folders, &legacy_auth_profiles);
            if auth_migrated {
                session_store
                    .write_tree(&document.folders)
                    .map_err(ConfigStoreError::SessionTree)?;
            }
            migrated = true;
            warnings.push(ConfigWarning::StorageNotice {
                message: "migrated inline auth profiles from config.toml into sessions/".to_owned(),
            });
        }

        let (mut key_catalog, key_notices) = KeyCatalog::load(&self.root);
        for notice in key_notices {
            warnings.push(ConfigWarning::StorageNotice { message: notice });
        }
        let legacy_keys = std::mem::take(&mut document.keys);
        if key_catalog.to_vec().is_empty() && !legacy_keys.is_empty() {
            key_catalog.replace_from_vec(legacy_keys);
            key_catalog
                .write_all()
                .map_err(ConfigStoreError::KeyCatalog)?;
            document.keys = key_catalog.to_vec();
            migrated = true;
            warnings.push(ConfigWarning::StorageNotice {
                message: "migrated inline keys from config.toml into keys/".to_owned(),
            });
        } else {
            document.keys = key_catalog.to_vec();
            if !legacy_keys.is_empty() {
                migrated = true;
                warnings.push(ConfigWarning::StorageNotice {
                    message:
                        "dropped legacy inline keys from config.toml because keys/ already exists"
                            .to_owned(),
                });
            }
        }

        let (proxy_catalog, proxy_notices) = ProxyCatalog::load(&self.root);
        for notice in proxy_notices {
            warnings.push(ConfigWarning::StorageNotice { message: notice });
        }
        let disk_proxies = proxy_catalog.into_map();
        let legacy_proxies = std::mem::take(&mut document.proxy_profiles);
        if disk_proxies.is_empty() && !legacy_proxies.is_empty() {
            self.save_proxies(&legacy_proxies)?;
            document.proxy_profiles = legacy_proxies;
            migrated = true;
            warnings.push(ConfigWarning::StorageNotice {
                message: "migrated inline proxy profiles from config.toml into proxies/".to_owned(),
            });
        } else {
            document.proxy_profiles = disk_proxies;
            if !legacy_proxies.is_empty() {
                migrated = true;
                warnings.push(ConfigWarning::StorageNotice {
                    message: "dropped legacy inline proxy profiles from config.toml because proxies/ already exists".to_owned(),
                });
            }
        }

        let (disk_history, history_warnings) = self.load_quick_connect_history();
        warnings.extend(history_warnings);
        let legacy_history = std::mem::take(&mut document.quick_connect.history);
        match disk_history {
            None if !legacy_history.is_empty() => {
                self.save_quick_connect_history(&legacy_history)?;
                document.quick_connect.history = legacy_history;
                migrated = true;
                warnings.push(ConfigWarning::StorageNotice {
                    message: "migrated quick_connect.history from config.toml into quick_connect_history.toml".to_owned(),
                });
            }
            Some(history) => {
                document.quick_connect.history = history;
                if !legacy_history.is_empty() {
                    migrated = true;
                    warnings.push(ConfigWarning::StorageNotice {
                        message: "dropped legacy inline quick_connect.history from config.toml because quick_connect_history.toml already exists".to_owned(),
                    });
                }
            }
            None => {}
        }

        if migrated {
            // Rewrite config.toml without externalized sections.
            self.save(document)?;
        }
        Ok(())
    }

    fn load_quick_connect_history(&self) -> (Option<Vec<QuickConnectEntry>>, Vec<ConfigWarning>) {
        let path = self.quick_connect_history_file();
        if !path.exists() {
            return (None, Vec::new());
        }
        let mut warnings = Vec::new();
        let input = match fs::read_to_string(&path) {
            Ok(input) => input,
            Err(error) => {
                warnings.push(ConfigWarning::StorageNotice {
                    message: format!("failed to read {}: {error}", path.display()),
                });
                return (Some(Vec::new()), warnings);
            }
        };
        let mut parsed: QuickConnectHistoryFile = match toml::from_str(&input) {
            Ok(doc) => doc,
            Err(error) => {
                warnings.push(ConfigWarning::StorageNotice {
                    message: format!("failed to parse {}: {error}", path.display()),
                });
                return (Some(Vec::new()), warnings);
            }
        };
        parsed
            .history
            .retain_mut(|entry| match parse_quick_connect(&entry.target) {
                Ok(target) => {
                    entry.target = target.canonical();
                    true
                }
                Err(error) => {
                    warnings.push(ConfigWarning::InvalidQuickConnectTarget {
                        target: std::mem::take(&mut entry.target),
                        error,
                    });
                    false
                }
            });
        (Some(parsed.history), warnings)
    }

    pub fn load_known_hosts(&self) -> Result<KnownHosts, ConfigStoreError> {
        fs::create_dir_all(&self.root)?;
        let path = self.known_hosts_file();
        if !path.exists() {
            self.save_known_hosts(&KnownHosts::new())?;
            return Ok(KnownHosts::new());
        }
        let input = fs::read_to_string(&path)?;
        let document: KnownHostsDocument = toml::from_str(&input)
            .map_err(|error| ConfigStoreError::KnownHostsSchema(error.to_string()))?;
        Ok(document.into_known_hosts())
    }

    pub fn save_known_hosts(&self, known_hosts: &KnownHosts) -> Result<(), ConfigStoreError> {
        fs::create_dir_all(&self.root)?;
        let path = self.known_hosts_file();
        let tmp_path = path.with_extension("toml.tmp");
        let toml = toml::to_string_pretty(&KnownHostsDocument::from_known_hosts(known_hosts))
            .map_err(ConfigStoreError::Serialize)?;
        fs::write(&tmp_path, toml)?;
        fs::rename(tmp_path, path)?;
        Ok(())
    }

    fn backup_and_reset(
        &self,
        path: PathBuf,
        _cause: ConfigStoreError,
    ) -> Result<(LoadOutcome, Vec<ConfigWarning>), ConfigStoreError> {
        let backup_path = self.backup_path();
        fs::rename(&path, &backup_path)?;
        let document = ConfigDocument::default();
        self.save(&document)?;
        Ok((
            LoadOutcome {
                document,
                recovered_from_backup: Some(backup_path),
            },
            Vec::new(),
        ))
    }

    fn backup_path(&self) -> PathBuf {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default();
        self.root.join(format!("config.toml.{millis}.bak"))
    }
}

fn inline_auth_profiles_into_tree(
    folders: &mut [FolderProfile],
    auth_profiles: &BTreeMap<String, AuthProfile>,
) -> bool {
    let mut changed = false;
    for folder in folders {
        if folder.auth.is_none() {
            if let Some(auth_id) = folder.auth_profile_id.as_deref() {
                if let Some(profile) = auth_profiles.get(auth_id) {
                    folder.auth = Some(profile.clone());
                    folder.auth_profile_id = None;
                    changed = true;
                }
            }
        }
        for session in &mut folder.sessions {
            if session.auth.is_none() {
                if let Some(auth_id) = session.auth_profile_id.as_deref() {
                    if let Some(profile) = auth_profiles.get(auth_id) {
                        session.auth = Some(profile.clone());
                        session.auth_profile_id = None;
                        changed = true;
                    }
                }
            }
        }
        if inline_auth_profiles_into_tree(&mut folder.folders, auth_profiles) {
            changed = true;
        }
    }
    changed
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct QuickConnectHistoryFile {
    #[serde(default)]
    history: Vec<QuickConnectEntry>,
}

/// Persistence errors.
#[derive(Debug)]
pub enum ConfigStoreError {
    Io(io::Error),
    Schema(ConfigSchemaError),
    KnownHostsSchema(String),
    Serialize(toml::ser::Error),
    SessionTree(crate::sessions::SessionTreeError),
    KeyCatalog(crate::keys::KeyCatalogError),
    ProxyCatalog(ProxyCatalogError),
}

impl std::fmt::Display for ConfigStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "configuration I/O error: {error}"),
            Self::Schema(error) => write!(f, "configuration schema error: {error}"),
            Self::KnownHostsSchema(error) => write!(f, "known_hosts schema error: {error}"),
            Self::Serialize(error) => write!(f, "configuration serialization error: {error}"),
            Self::SessionTree(error) => write!(f, "session tree error: {error}"),
            Self::KeyCatalog(error) => write!(f, "key catalog error: {error}"),
            Self::ProxyCatalog(error) => write!(f, "proxy catalog error: {error}"),
        }
    }
}

impl std::error::Error for ConfigStoreError {}

impl From<io::Error> for ConfigStoreError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<toml::ser::Error> for ConfigStoreError {
    fn from(value: toml::ser::Error) -> Self {
        Self::Serialize(value)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct KnownHostsDocument {
    #[serde(default)]
    entries: BTreeMap<String, KnownHostAlgorithms>,
}

/// `known_hosts.toml` value for one `host:port` endpoint.
///
/// New files store `algorithm = "SHA256:…"` rows so every host-key algorithm
/// keeps its own pin. Older files stored a single
/// `{ algorithm = "…", fingerprint = "…" }` record; that shape is still read
/// and migrated on the next save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum KnownHostAlgorithms {
    Legacy(KnownHostFingerprintRecord),
    ByAlgorithm(BTreeMap<String, String>),
}

impl KnownHostsDocument {
    fn from_known_hosts(known_hosts: &KnownHosts) -> Self {
        let mut grouped: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (id, value) in known_hosts.snapshot() {
            let endpoint = format!("{}:{}", id.host, id.port);
            grouped
                .entry(endpoint)
                .or_default()
                .insert(id.algorithm, value.fingerprint);
        }
        Self {
            entries: grouped
                .into_iter()
                .map(|(endpoint, algorithms)| {
                    (endpoint, KnownHostAlgorithms::ByAlgorithm(algorithms))
                })
                .collect(),
        }
    }

    fn into_known_hosts(self) -> KnownHosts {
        let mut entries = BTreeMap::new();
        for (endpoint, records) in self.entries {
            let Some((host, port_text)) = endpoint.rsplit_once(':') else {
                continue;
            };
            let Ok(port) = port_text.parse::<u16>() else {
                continue;
            };
            let rows: Vec<(String, String)> = match records {
                KnownHostAlgorithms::Legacy(record) => {
                    vec![(record.algorithm, record.fingerprint)]
                }
                KnownHostAlgorithms::ByAlgorithm(algorithms) => algorithms.into_iter().collect(),
            };
            for (algorithm, fingerprint) in rows {
                entries.insert(
                    KnownHostId::new(host, port, &algorithm),
                    HostKeyFingerprint {
                        algorithm,
                        // Legacy pins stored raw key-blob hex; migrate to OpenSSH SHA256 on read
                        // so Known Hosts UI and trust compare see the modern form.
                        fingerprint: normalize_host_key_fingerprint(&fingerprint),
                    },
                );
            }
        }
        KnownHosts::from_snapshot(entries)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KnownHostFingerprintRecord {
    algorithm: String,
    fingerprint: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_toml() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        let document = ConfigDocument::default();

        store.save(&document).expect("save");
        let outcome = store.load_or_recover().expect("load");

        assert_eq!(outcome.document, document);
        assert!(outcome.recovered_from_backup.is_none());
    }

    #[test]
    fn load_reports_sanitize_warnings_and_drops_invalid_targets() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        fs::create_dir_all(temp.path()).expect("mkdir");
        fs::write(
            store.config_file(),
            r#"
schema_version = 2

[[quick_connect.history]]
target = "not a host"
"#,
        )
        .expect("write config");

        let (outcome, warnings) = store
            .load_or_recover_with_warnings()
            .expect("load with warnings");

        assert!(outcome.recovered_from_backup.is_none());
        assert!(outcome.document.quick_connect.history.is_empty());
        assert!(matches!(
            warnings.as_slice(),
            [ConfigWarning::InvalidQuickConnectTarget { target, .. }] if target == "not a host"
        ));
    }

    #[test]
    fn backs_up_damaged_toml_and_resets() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        fs::create_dir_all(temp.path()).expect("mkdir");
        fs::write(store.config_file(), "not = [valid").expect("write bad config");

        let outcome = store.load_or_recover().expect("recover");

        assert_eq!(outcome.document, ConfigDocument::default());
        let backup = outcome.recovered_from_backup.expect("backup");
        assert!(backup.exists());
        assert!(store.config_file().exists());
    }

    #[test]
    fn saves_and_loads_known_hosts() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        let mut known_hosts = KnownHosts::new();
        known_hosts.pin(
            "example.test",
            22,
            HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:abc123".to_owned(),
            },
        );
        known_hosts.pin(
            "example.test",
            22,
            HostKeyFingerprint {
                algorithm: "ecdsa-sha2-nistp256".to_owned(),
                fingerprint: "SHA256:def456".to_owned(),
            },
        );

        store
            .save_known_hosts(&known_hosts)
            .expect("save known_hosts");
        let loaded = store.load_known_hosts().expect("load known_hosts");

        assert_eq!(loaded, known_hosts);
        assert_eq!(loaded.snapshot().len(), 2);
        assert_eq!(
            loaded
                .get("example.test", 22, "ssh-ed25519")
                .expect("ed25519 entry")
                .fingerprint,
            "SHA256:abc123"
        );
        assert_eq!(
            loaded
                .get("example.test", 22, "ecdsa-sha2-nistp256")
                .expect("ecdsa entry")
                .fingerprint,
            "SHA256:def456"
        );
    }

    #[test]
    fn loads_legacy_single_record_and_resaves_as_per_algorithm_rows() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        fs::create_dir_all(temp.path()).expect("mkdir");
        fs::write(
            store.known_hosts_file(),
            r#"
[entries."legacy.example.test:22"]
algorithm = "ssh-ed25519"
fingerprint = "SHA256:legacy"
"#,
        )
        .expect("write legacy known_hosts");

        let mut loaded = store.load_known_hosts().expect("load legacy known_hosts");
        assert_eq!(
            loaded
                .get("legacy.example.test", 22, "ssh-ed25519")
                .expect("legacy entry"),
            &HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: "SHA256:legacy".to_owned(),
            }
        );
        loaded.pin(
            "legacy.example.test",
            22,
            HostKeyFingerprint {
                algorithm: "ecdsa-sha2-nistp256".to_owned(),
                fingerprint: "SHA256:new-algorithm".to_owned(),
            },
        );
        store
            .save_known_hosts(&loaded)
            .expect("save migrated known_hosts");
        let saved = fs::read_to_string(store.known_hosts_file()).expect("read saved file");
        assert!(
            saved.contains("ssh-ed25519 = \"SHA256:legacy\""),
            "legacy entry should be rewritten as an algorithm row: {saved}"
        );
        assert!(
            saved.contains("ecdsa-sha2-nistp256 = \"SHA256:new-algorithm\""),
            "new algorithm should share the same host:port table: {saved}"
        );
        let reloaded = store.load_known_hosts().expect("reload migrated file");
        assert_eq!(reloaded, loaded);
    }

    #[test]
    fn loads_legacy_key_blob_hex_as_openssh_sha256_fingerprint() {
        use yshell_ssh::{legacy_key_blob_hex, openssh_sha256_fingerprint};

        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        let key_blob = b"0123456789abcdef0123456789abcdef";
        let mut known_hosts = KnownHosts::new();
        known_hosts.pin(
            "legacy.example.test",
            22,
            HostKeyFingerprint {
                algorithm: "ssh-ed25519".to_owned(),
                fingerprint: legacy_key_blob_hex(key_blob),
            },
        );
        store
            .save_known_hosts(&known_hosts)
            .expect("save known_hosts");

        let loaded = store.load_known_hosts().expect("load known_hosts");
        let entry = loaded
            .get("legacy.example.test", 22, "ssh-ed25519")
            .expect("legacy entry");
        assert_eq!(
            entry.fingerprint,
            openssh_sha256_fingerprint(key_blob),
            "known_hosts.toml legacy hex should normalize on read"
        );
    }

    #[test]
    fn migrates_legacy_inline_folders_and_keys_to_files() {
        use crate::schema::{Encoding, FolderProfile, KeyProfile, SessionProfile, SessionType};

        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        fs::create_dir_all(temp.path()).expect("mkdir");
        fs::write(
            store.config_file(),
            r#"
schema_version = 2

[[folders]]
id = "folder-1"
name = "Prod"

[[folders.sessions]]
id = "saved-web"
name = "web"
host = "web.example.test"

[[keys]]
id = "key-1"
label = "Work"
algorithm = "ssh-ed25519"
fingerprint = "SHA256:abc"
public_key = "ssh-ed25519 AAAA work"
secret_ref = "local://yshell/keys/key-1/material"
"#,
        )
        .expect("write legacy config");

        let (outcome, warnings) = store.load_or_recover_with_warnings().expect("load+migrate");
        assert!(outcome.recovered_from_backup.is_none());
        assert_eq!(outcome.document.folders.len(), 1);
        assert_eq!(outcome.document.folders[0].name, "Prod");
        assert_eq!(
            outcome.document.folders[0].sessions[0].host,
            "web.example.test"
        );
        let migrated_session = &outcome.document.folders[0].sessions[0];
        assert_eq!(migrated_session.session_type, SessionType::Ssh);
        assert_eq!(migrated_session.encoding, Encoding::default());
        assert!(migrated_session.telnet.is_none());
        assert!(migrated_session.serial.is_none());
        assert!(migrated_session.algorithms.is_none());
        assert_eq!(outcome.document.keys.len(), 1);
        assert_eq!(outcome.document.keys[0].label, "Work");
        assert!(temp.path().join("sessions/Prod/web.toml").exists());
        assert!(temp.path().join("keys/Work.toml").exists());
        assert!(warnings.iter().any(|warning| {
            matches!(warning, ConfigWarning::StorageNotice { message } if message.contains("migrated"))
        }));

        let rewritten = fs::read_to_string(store.config_file()).expect("rewritten");
        assert!(!rewritten.contains("[[folders]]"));
        assert!(!rewritten.contains("[[keys]]"));

        // Second load uses the file trees, not inline TOML.
        let reloaded = store.load_or_recover().expect("reload");
        assert_eq!(reloaded.document.folders[0].sessions[0].id, "saved-web");
        assert_eq!(
            reloaded.document.folders[0].sessions[0].session_type,
            SessionType::Ssh
        );
        assert_eq!(
            reloaded.document.folders[0].sessions[0].encoding,
            Encoding::default()
        );
        assert_eq!(reloaded.document.keys[0].id, "key-1");

        // Sanity: helpers still construct the expected types.
        let _ = FolderProfile::new("x", "X");
        let _ = SessionProfile::new("y", "y", "h");
        let _ = KeyProfile {
            id: "z".to_owned(),
            label: "Z".to_owned(),
            algorithm: String::new(),
            fingerprint: String::new(),
            public_key: String::new(),
            secret_ref: String::new(),
            passphrase_secret_ref: None,
            comment: None,
        };
    }

    #[test]
    fn migrates_legacy_auth_proxies_history_and_drops_tunnel_from_config() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        fs::create_dir_all(temp.path()).expect("mkdir");
        fs::write(
            store.config_file(),
            r#"
schema_version = 2

[quick_connect]
enabled = true
limit = 15

[[quick_connect.history]]
target = "ops@bastion.example.test:2222"
last_used_at = 1725000000
use_count = 4

[auth_profiles.auth-folder]
id = "auth-folder"
name = "Folder Agent"
[auth_profiles.auth-folder.method]
type = "agent"

[auth_profiles.auth-web]
id = "auth-web"
name = "Web Password"
[auth_profiles.auth-web.method]
type = "password"
secret_key = "local://yshell/auth-web/password"

[proxy_profiles.proxy-1]
id = "proxy-1"
name = "Corp HTTP"
protocol = "http_connect"
host = "proxy.example.test"
port = 8080

[tunnel]
[[tunnel.forwards]]
name = "legacy"
enabled = true
kind = "local"
bind_host = "127.0.0.1"
bind_port = 8080
target_host = "db.internal"
target_port = 5432

[[folders]]
id = "folder-prod"
name = "Prod"
auth_profile_id = "auth-folder"

[[folders.sessions]]
id = "saved-web"
name = "web"
host = "web.example.test"
auth_profile_id = "auth-web"
"#,
        )
        .expect("write legacy config");

        let (outcome, warnings) = store.load_or_recover_with_warnings().expect("load+migrate");
        assert!(outcome.recovered_from_backup.is_none());
        assert!(warnings.iter().any(|warning| {
            matches!(warning, ConfigWarning::StorageNotice { message } if message.contains("migrated"))
        }));

        let folder = &outcome.document.folders[0];
        assert!(folder.auth_profile_id.is_none());
        assert_eq!(
            folder.auth.as_ref().expect("folder inline auth").name,
            "Folder Agent"
        );
        let session = &folder.sessions[0];
        assert!(session.auth_profile_id.is_none());
        assert_eq!(
            session.auth.as_ref().expect("session inline auth").name,
            "Web Password"
        );
        assert_eq!(outcome.document.proxy_profiles.len(), 1);
        assert_eq!(
            outcome
                .document
                .proxy_profiles
                .get("proxy-1")
                .expect("proxy")
                .host,
            "proxy.example.test"
        );
        assert_eq!(outcome.document.quick_connect.history.len(), 1);
        assert_eq!(
            outcome.document.quick_connect.history[0].target,
            "ops@bastion.example.test:2222"
        );
        assert!(store.quick_connect_history_file().exists());
        assert!(store.proxies_dir().join("Corp HTTP.toml").exists());

        let rewritten = fs::read_to_string(store.config_file()).expect("rewritten");
        assert!(!rewritten.contains("auth_profiles"), "{rewritten}");
        assert!(!rewritten.contains("proxy_profiles"), "{rewritten}");
        assert!(!rewritten.contains("history"), "{rewritten}");
        assert!(!rewritten.contains("[tunnel]"), "{rewritten}");

        let reloaded = store.load_or_recover().expect("reload");
        assert_eq!(
            reloaded.document.folders[0].sessions[0]
                .auth
                .as_ref()
                .expect("reloaded session auth")
                .name,
            "Web Password"
        );
        assert_eq!(
            reloaded.document.proxy_profiles.get("proxy-1"),
            outcome.document.proxy_profiles.get("proxy-1")
        );
        assert_eq!(
            reloaded.document.quick_connect.history,
            outcome.document.quick_connect.history
        );
    }

    #[test]
    fn new_session_types_and_ui_flag_persist_through_store() {
        use crate::schema::{
            SerialParity, SerialProfile, SessionProfile, SessionType, TelnetLocalEcho,
            TelnetProfile,
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(temp.path());
        let mut folder = FolderProfile::new("folder-proto", "Protocols");
        let mut telnet =
            SessionProfile::new_telnet("telnet-1", "Router", "router.example.test", 2323);
        telnet.telnet = Some(TelnetProfile {
            local_echo: TelnetLocalEcho::Disabled,
        });
        let serial = SessionProfile::new_serial(
            "serial-1",
            "Console",
            SerialProfile {
                port: "COM7".to_owned(),
                baud_rate: 57_600,
                data_bits: 7,
                parity: SerialParity::Even,
                ..SerialProfile::default()
            },
        );
        let local = SessionProfile::new_local("local-1", "Local Shell");
        folder.sessions.push(telnet.clone());
        folder.sessions.push(serial.clone());
        folder.sessions.push(local.clone());
        let mut document = ConfigDocument::default();
        document.ui.new_page_quick_connect = false;
        document.folders.push(folder);

        store.save_all(&document).expect("save all");
        let outcome = store.load_or_recover().expect("load");
        assert!(outcome.recovered_from_backup.is_none());
        assert!(!outcome.document.ui.new_page_quick_connect);
        assert_eq!(outcome.document.folders.len(), 1);
        let loaded_telnet = outcome.document.folders[0]
            .sessions
            .iter()
            .find(|session| session.id == "telnet-1")
            .expect("telnet session");
        let loaded_serial = outcome.document.folders[0]
            .sessions
            .iter()
            .find(|session| session.id == "serial-1")
            .expect("serial session");
        let loaded_local = outcome.document.folders[0]
            .sessions
            .iter()
            .find(|session| session.id == "local-1")
            .expect("local session");
        assert_eq!(loaded_telnet, &telnet);
        assert_eq!(loaded_telnet.session_type, SessionType::Telnet);
        assert_eq!(loaded_serial, &serial);
        assert_eq!(loaded_serial.session_type, SessionType::Serial);
        assert_eq!(loaded_local, &local);
        assert_eq!(loaded_local.session_type, SessionType::Local);
    }
}
