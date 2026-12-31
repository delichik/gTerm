//! Host-owned plugin registry and per-plugin settings storage.
//!
//! Layout under `{config_root}/plugins/`:
//!
//! ```text
//! plugins/
//!   state.toml            registry: schema_version + [plugins.<id>]
//!   settings/<id>.toml    per-plugin settings: top-level TOML table
//! ```
//!
//! This storage is independent from `config.toml` and [`crate::ConfigDocument`].
//! Plugin records and settings keep unknown TOML fields so files written by a
//! newer build round-trip without data loss. Secret material is never stored
//! here; callers pass references such as `secret_ref` as ordinary string values.

use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Directory name under the config root that holds plugin state.
pub const PLUGINS_DIR_NAME: &str = "plugins";

/// Registry file name inside the plugins directory.
pub const REGISTRY_FILE_NAME: &str = "state.toml";

/// Directory name inside the plugins directory that holds per-plugin settings.
pub const SETTINGS_DIR_NAME: &str = "settings";

/// Schema version written for new plugin registries.
pub const PLUGIN_REGISTRY_SCHEMA_VERSION: u32 = 1;

/// A single registered plugin and its host-controlled enabled flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRecord {
    /// Stable plugin identifier (lowercase ASCII slug).
    pub id: String,
    /// Whether the host is allowed to load the plugin.
    pub enabled: bool,
}

impl PluginRecord {
    /// Creates a record for `id`.
    #[must_use]
    pub fn new(id: impl Into<String>, enabled: bool) -> Self {
        Self {
            id: id.into(),
            enabled,
        }
    }
}

/// Plugin registry persisted in `plugins/state.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRegistry {
    /// Version of the on-disk registry layout.
    pub schema_version: u32,
    /// Registered plugins keyed by id.
    pub plugins: BTreeMap<String, PluginRecord>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self {
            schema_version: PLUGIN_REGISTRY_SCHEMA_VERSION,
            plugins: BTreeMap::new(),
        }
    }
}

impl PluginRegistry {
    /// Returns whether `id` is registered and enabled.
    #[must_use]
    pub fn is_enabled(&self, id: &str) -> bool {
        self.plugins.get(id).is_some_and(|record| record.enabled)
    }
}

/// Free-form settings for one plugin.
///
/// `values` is the top-level table of `plugins/settings/<id>.toml`; every key
/// read from disk, including unknown or newer fields, is retained here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PluginSettings {
    /// Top-level settings entries.
    pub values: BTreeMap<String, toml::Value>,
}

impl PluginSettings {
    /// Empty settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether there are no settings entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Looks up one settings entry.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&toml::Value> {
        self.values.get(key)
    }

    /// Inserts one settings entry, returning the previous value if present.
    pub fn insert(&mut self, key: impl Into<String>, value: toml::Value) -> Option<toml::Value> {
        self.values.insert(key.into(), value)
    }
}

/// Errors from plugin registry or settings persistence.
#[derive(Debug)]
pub enum PluginStoreError {
    /// Filesystem failure while reading, writing, or deleting plugin state.
    Io(io::Error),
    /// The supplied plugin id is not a safe lowercase ASCII slug.
    InvalidId(String),
    /// TOML serialization failure.
    Serialize(toml::ser::Error),
    /// A plugin settings file exists but is not valid TOML.
    Parse {
        /// Path of the file that failed to parse.
        path: PathBuf,
        /// Parser error message.
        message: String,
    },
}

impl fmt::Display for PluginStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "plugin store I/O error: {error}"),
            Self::InvalidId(id) => write!(
                f,
                "invalid plugin id `{id}`: expected lowercase ASCII letters, digits, `.`, `_`, or `-`, not starting with `.` and not containing `..`"
            ),
            Self::Serialize(error) => write!(f, "plugin store serialization error: {error}"),
            Self::Parse { path, message } => {
                write!(f, "failed to parse plugin settings {}: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for PluginStoreError {}

impl From<io::Error> for PluginStoreError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<toml::ser::Error> for PluginStoreError {
    fn from(value: toml::ser::Error) -> Self {
        Self::Serialize(value)
    }
}

/// Returns whether `id` is a safe plugin id.
///
/// Valid ids are non-empty lowercase ASCII slugs made of letters, digits,
/// `.`, `_`, and `-`; they never start with `.` and never contain `..`.
#[must_use]
pub fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty() || id.starts_with('.') || id.contains("..") {
        return false;
    }
    id.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
    })
}

/// Validates `id`, returning [`PluginStoreError::InvalidId`] when unsafe.
pub fn validate_plugin_id(id: &str) -> Result<(), PluginStoreError> {
    if is_valid_plugin_id(id) {
        Ok(())
    } else {
        Err(PluginStoreError::InvalidId(id.to_owned()))
    }
}

/// Host-owned plugin registry and settings store rooted at
/// `{config_root}/plugins`.
///
/// The registry is loaded at construction and refreshed before each mutation.
/// Unknown top-level content and unknown fields inside plugin records are
/// retained across writes.
#[derive(Debug, Clone)]
pub struct PluginStore {
    root: PathBuf,
    registry: PluginRegistry,
    /// Unknown top-level registry keys (everything except `schema_version`
    /// and `plugins`).
    top_level_extra: toml::Table,
    /// Unknown fields inside each loaded record, keyed by plugin id.
    record_extras: BTreeMap<String, toml::Table>,
    /// Raw `[plugins.*]` entries that could not be read as known records.
    unparsed_plugins: BTreeMap<String, toml::Value>,
    /// Original `plugins` value when it was not a table.
    raw_plugins_non_table: Option<toml::Value>,
    /// Whether the on-disk registry was unreadable or invalid TOML.
    registry_corrupt: bool,
}

impl PluginStore {
    /// Creates a store rooted at `{config_root}/plugins` and loads its registry.
    ///
    /// A missing, damaged, or newer-schema registry never panics. A damaged
    /// file loads as an empty registry and is backed up before the next write.
    #[must_use]
    pub fn new(config_root: impl AsRef<Path>) -> Self {
        let mut store = Self {
            root: config_root.as_ref().join(PLUGINS_DIR_NAME),
            registry: PluginRegistry::default(),
            top_level_extra: toml::Table::new(),
            record_extras: BTreeMap::new(),
            unparsed_plugins: BTreeMap::new(),
            raw_plugins_non_table: None,
            registry_corrupt: false,
        };
        store.refresh_from_disk();
        store
    }

    /// Directory that holds plugin state, `{config_root}/plugins`.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Registry file path, `plugins/state.toml`.
    #[must_use]
    pub fn registry_file(&self) -> PathBuf {
        self.root.join(REGISTRY_FILE_NAME)
    }

    /// Directory that holds per-plugin settings, `plugins/settings`.
    #[must_use]
    pub fn settings_dir(&self) -> PathBuf {
        self.root.join(SETTINGS_DIR_NAME)
    }

    /// Returns the path of a plugin's settings file, rejecting unsafe ids.
    pub fn settings_file(&self, id: &str) -> Result<PathBuf, PluginStoreError> {
        validate_plugin_id(id)?;
        Ok(self.settings_dir().join(format!("{id}.toml")))
    }

    /// Reads the registry file from disk and returns the known plugin records.
    ///
    /// A missing, damaged, or newer-schema file is tolerated. Unknown content is
    /// retained by the store for later writes, not exposed in the typed result.
    #[must_use]
    pub fn load_registry(&self) -> PluginRegistry {
        self.read_registry().registry
    }

    /// Snapshot of the registry currently held in memory.
    #[must_use]
    pub fn registry(&self) -> PluginRegistry {
        self.registry.clone()
    }

    /// Re-reads registry state from disk into this store and returns it.
    pub fn reload(&mut self) -> PluginRegistry {
        self.refresh_from_disk();
        self.registry.clone()
    }

    /// Registers `id` or updates its enabled flag, then writes `state.toml`.
    ///
    /// Unknown top-level and per-record fields already on disk are preserved.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), PluginStoreError> {
        validate_plugin_id(id)?;
        self.refresh_from_disk();
        match self.registry.plugins.get_mut(id) {
            Some(record) => {
                if record.enabled == enabled && record.id == id {
                    return Ok(());
                }
                record.id = id.to_owned();
                record.enabled = enabled;
            }
            None => {
                self.registry.plugins.insert(
                    id.to_owned(),
                    PluginRecord {
                        id: id.to_owned(),
                        enabled,
                    },
                );
            }
        }
        self.save_registry()
    }

    /// Registers a plugin with its initial enabled flag.
    ///
    /// Equivalent to [`Self::set_enabled`]; provided to make first registration
    /// explicit at call sites.
    pub fn register(&mut self, id: &str, enabled: bool) -> Result<(), PluginStoreError> {
        self.set_enabled(id, enabled)
    }

    /// Removes a plugin record from the registry and rewrites `state.toml`.
    ///
    /// Removing an unregistered id is a no-op. Per-plugin settings are left in
    /// place; call [`Self::delete_settings`] as well to remove them.
    pub fn remove(&mut self, id: &str) -> Result<(), PluginStoreError> {
        validate_plugin_id(id)?;
        self.refresh_from_disk();
        let mut changed = self.registry.plugins.remove(id).is_some();
        changed |= self.record_extras.remove(id).is_some();
        changed |= self.unparsed_plugins.remove(id).is_some();
        if changed {
            self.save_registry()?;
        }
        Ok(())
    }

    /// Loads settings for `id`; a missing file yields empty settings.
    ///
    /// Invalid ids are rejected before touching the filesystem. A damaged file
    /// returns [`PluginStoreError::Parse`] rather than panicking.
    pub fn load_settings(&self, id: &str) -> Result<PluginSettings, PluginStoreError> {
        let path = self.settings_file(id)?;
        let input = match fs::read_to_string(&path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(PluginSettings::default());
            }
            Err(error) => return Err(PluginStoreError::Io(error)),
        };
        let table =
            toml::from_str::<toml::Table>(&input).map_err(|error| PluginStoreError::Parse {
                path,
                message: error.to_string(),
            })?;
        Ok(PluginSettings {
            values: table.into_iter().collect(),
        })
    }

    /// Atomically writes `settings` for `id` to `settings/<id>.toml`.
    ///
    /// Settings are stored flat as the top-level TOML table (no wrapper key).
    pub fn save_settings(
        &self,
        id: &str,
        settings: &PluginSettings,
    ) -> Result<(), PluginStoreError> {
        let path = self.settings_file(id)?;
        let body = toml::to_string_pretty(&settings.values)?;
        write_atomic(&path, &body)
    }

    /// Deletes settings for `id`; deleting a missing file is a no-op.
    pub fn delete_settings(&self, id: &str) -> Result<(), PluginStoreError> {
        let path = self.settings_file(id)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(PluginStoreError::Io(error)),
        }
    }

    /// Lists ids that have a settings file, ignoring unrelated or invalid files.
    pub fn list_settings_ids(&self) -> Result<Vec<String>, PluginStoreError> {
        let directory = self.settings_dir();
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(PluginStoreError::Io(error)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path.extension().and_then(|extension| extension.to_str()) != Some("toml") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if is_valid_plugin_id(stem) {
                ids.push(stem.to_owned());
            }
        }
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    fn read_registry(&self) -> LoadedRegistry {
        let path = self.registry_file();
        let input = match fs::read_to_string(&path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return LoadedRegistry::default();
            }
            Err(_) => {
                return LoadedRegistry {
                    corrupt: true,
                    ..LoadedRegistry::default()
                };
            }
        };
        match toml::from_str::<toml::Table>(&input) {
            Ok(table) => LoadedRegistry::from_table(table),
            Err(_) => LoadedRegistry {
                corrupt: true,
                ..LoadedRegistry::default()
            },
        }
    }

    fn refresh_from_disk(&mut self) {
        let loaded = self.read_registry();
        self.registry = loaded.registry;
        self.top_level_extra = loaded.top_level_extra;
        self.record_extras = loaded.record_extras;
        self.unparsed_plugins = loaded.unparsed_plugins;
        self.raw_plugins_non_table = loaded.raw_plugins_non_table;
        self.registry_corrupt = loaded.corrupt;
    }

    fn build_registry_table(&self) -> toml::Table {
        let mut table = self.top_level_extra.clone();
        table.insert(
            "schema_version".to_owned(),
            toml::Value::Integer(i64::from(self.registry.schema_version)),
        );

        if self.registry.plugins.is_empty() && self.unparsed_plugins.is_empty() {
            if let Some(raw_plugins) = &self.raw_plugins_non_table {
                table.insert("plugins".to_owned(), raw_plugins.clone());
            }
            return table;
        }

        let mut plugins = toml::Table::new();
        for (key, value) in &self.unparsed_plugins {
            plugins.insert(key.clone(), value.clone());
        }
        for record in self.registry.plugins.values() {
            let mut entry = self
                .record_extras
                .get(&record.id)
                .cloned()
                .unwrap_or_default();
            entry.insert("id".to_owned(), toml::Value::String(record.id.clone()));
            entry.insert("enabled".to_owned(), toml::Value::Boolean(record.enabled));
            plugins.insert(record.id.clone(), toml::Value::Table(entry));
        }
        table.insert("plugins".to_owned(), toml::Value::Table(plugins));
        table
    }

    fn save_registry(&mut self) -> Result<(), PluginStoreError> {
        let path = self.registry_file();
        let body = toml::to_string_pretty(&self.build_registry_table())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if self.registry_corrupt && path.exists() {
            let backup = self.registry_backup_path();
            fs::rename(&path, &backup)?;
        }
        write_atomic(&path, &body)?;
        self.registry_corrupt = false;
        Ok(())
    }

    fn registry_backup_path(&self) -> PathBuf {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default();
        self.root.join(format!("{REGISTRY_FILE_NAME}.{millis}.bak"))
    }
}

#[derive(Debug, Clone, Default)]
struct LoadedRegistry {
    registry: PluginRegistry,
    top_level_extra: toml::Table,
    record_extras: BTreeMap<String, toml::Table>,
    unparsed_plugins: BTreeMap<String, toml::Value>,
    raw_plugins_non_table: Option<toml::Value>,
    corrupt: bool,
}

impl LoadedRegistry {
    fn from_table(mut raw: toml::Table) -> Self {
        let schema_version = raw
            .get("schema_version")
            .and_then(toml::Value::as_integer)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value >= 1)
            .unwrap_or(PLUGIN_REGISTRY_SCHEMA_VERSION);
        raw.remove("schema_version");

        let mut registry = PluginRegistry {
            schema_version,
            plugins: BTreeMap::new(),
        };
        let mut record_extras = BTreeMap::new();
        let mut unparsed_plugins = BTreeMap::new();
        let mut raw_plugins_non_table = None;

        match raw.remove("plugins") {
            Some(toml::Value::Table(entries)) => {
                for (key, value) in entries {
                    let Some(entry) = value.as_table() else {
                        unparsed_plugins.insert(key, value);
                        continue;
                    };
                    if !is_valid_plugin_id(&key) {
                        unparsed_plugins.insert(key, value);
                        continue;
                    }
                    let enabled = entry
                        .get("enabled")
                        .and_then(toml::Value::as_bool)
                        .unwrap_or(false);
                    let mut extra = entry.clone();
                    extra.remove("id");
                    extra.remove("enabled");
                    registry.plugins.insert(
                        key.clone(),
                        PluginRecord {
                            id: key.clone(),
                            enabled,
                        },
                    );
                    record_extras.insert(key, extra);
                }
            }
            Some(other) => raw_plugins_non_table = Some(other),
            None => {}
        }

        Self {
            registry,
            top_level_extra: raw,
            record_extras,
            unparsed_plugins,
            raw_plugins_non_table,
            corrupt: false,
        }
    }
}

fn write_atomic(path: &Path, contents: &str) -> Result<(), PluginStoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("toml.tmp");
    fs::write(&tmp_path, contents)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}
