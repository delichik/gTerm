//! Managed SSH proxy profiles as independent TOML files.
//!
//! Layout: `{config_dir}/proxies/<name>.toml`. Passwords stay in the encrypted
//! secret store and are only referenced by `password_secret_key`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use crate::{names::sanitize_entry_name, schema::ProxyProfile};

/// Directory name under the config root that holds proxy profile TOML files.
pub const PROXIES_DIR_NAME: &str = "proxies";

/// In-memory catalog of proxy profiles plus helpers for disk persistence.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxyCatalog {
    proxies_dir: PathBuf,
    by_id: BTreeMap<String, ProxyProfile>,
}

/// Errors from loading or saving proxy profile files.
#[derive(Debug)]
pub enum ProxyCatalogError {
    Io(io::Error),
    Parse { path: PathBuf, message: String },
    Serialize(toml::ser::Error),
}

impl std::fmt::Display for ProxyCatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "proxy catalog I/O error: {error}"),
            Self::Parse { path, message } => {
                write!(f, "failed to parse proxy {}: {message}", path.display())
            }
            Self::Serialize(error) => write!(f, "proxy serialization error: {error}"),
        }
    }
}

impl std::error::Error for ProxyCatalogError {}

impl From<io::Error> for ProxyCatalogError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<toml::ser::Error> for ProxyCatalogError {
    fn from(value: toml::ser::Error) -> Self {
        Self::Serialize(value)
    }
}

impl ProxyCatalog {
    /// Empty catalog rooted at `proxies_dir`.
    #[must_use]
    pub fn new(proxies_dir: impl Into<PathBuf>) -> Self {
        Self {
            proxies_dir: proxies_dir.into(),
            by_id: BTreeMap::new(),
        }
    }

    /// Loads every `*.toml` file from `{config_root}/proxies/`.
    pub fn load(config_root: &Path) -> (Self, Vec<String>) {
        let proxies_dir = config_root.join(PROXIES_DIR_NAME);
        let mut catalog = Self::new(proxies_dir.clone());
        let mut warnings = Vec::new();
        let Ok(entries) = fs::read_dir(&proxies_dir) else {
            return (catalog, warnings);
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            match load_proxy_file(&path) {
                Ok(mut profile) => {
                    if profile.id.trim().is_empty() {
                        warnings.push(format!(
                            "skipped proxy file {} with empty id",
                            path.display()
                        ));
                        continue;
                    }
                    if profile.name.trim().is_empty() {
                        let stem = path
                            .file_stem()
                            .and_then(|value| value.to_str())
                            .unwrap_or(&profile.id);
                        profile.name = stem.to_owned();
                    }
                    if catalog.by_id.contains_key(&profile.id) {
                        warnings.push(format!(
                            "skipped proxy file {} with duplicate id '{}'",
                            path.display(),
                            profile.id
                        ));
                        continue;
                    }
                    catalog.by_id.insert(profile.id.clone(), profile);
                }
                Err(message) => warnings.push(message),
            }
        }
        (catalog, warnings)
    }

    /// Directory that holds proxy profile TOML files.
    #[must_use]
    pub fn proxies_dir(&self) -> &Path {
        &self.proxies_dir
    }

    /// Snapshot as a map keyed by proxy id.
    #[must_use]
    pub fn to_map(&self) -> BTreeMap<String, ProxyProfile> {
        self.by_id.clone()
    }

    /// Consumes the catalog and returns the map keyed by proxy id.
    #[must_use]
    pub fn into_map(self) -> BTreeMap<String, ProxyProfile> {
        self.by_id
    }

    /// Replaces the in-memory catalog from a map (does not touch disk).
    pub fn replace_from_map(&mut self, map: BTreeMap<String, ProxyProfile>) {
        self.by_id = map;
    }

    /// Writes every in-memory proxy to `{proxies_dir}/<name>.toml` and removes
    /// stale `.toml` files no longer in the catalog.
    pub fn write_all(&self) -> Result<(), ProxyCatalogError> {
        fs::create_dir_all(&self.proxies_dir)?;
        let planned = self.planned_file_stems();
        let expected_names: BTreeSet<String> = planned
            .iter()
            .map(|(stem, _)| format!("{stem}.toml"))
            .collect();

        for (stem, profile) in &planned {
            let path = self.proxies_dir.join(format!("{stem}.toml"));
            let tmp = path.with_extension("toml.tmp");
            let body = toml::to_string_pretty(profile)?;
            fs::write(&tmp, body)?;
            fs::rename(&tmp, &path)?;
        }

        if let Ok(entries) = fs::read_dir(&self.proxies_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !expected_names.contains(file_name) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        Ok(())
    }

    fn planned_file_stems(&self) -> Vec<(String, &ProxyProfile)> {
        let mut used_lower = BTreeSet::new();
        let mut out = Vec::with_capacity(self.by_id.len());
        for profile in self.by_id.values() {
            let preferred = sanitize_entry_name(&profile.name, &profile.id);
            let stem = if !used_lower.contains(&preferred.to_ascii_lowercase()) {
                preferred
            } else {
                let with_id =
                    sanitize_entry_name(&format!("{}-{}", preferred, profile.id), &profile.id);
                if !used_lower.contains(&with_id.to_ascii_lowercase()) {
                    with_id
                } else {
                    let mut n = 2usize;
                    loop {
                        let candidate = sanitize_entry_name(
                            &format!("{}-{}-{n}", preferred, profile.id),
                            &profile.id,
                        );
                        if !used_lower.contains(&candidate.to_ascii_lowercase()) {
                            break candidate;
                        }
                        n += 1;
                    }
                }
            };
            used_lower.insert(stem.to_ascii_lowercase());
            out.push((stem, profile));
        }
        out
    }
}

fn load_proxy_file(path: &Path) -> Result<ProxyProfile, String> {
    let input = fs::read_to_string(path)
        .map_err(|error| format!("failed to read proxy {}: {error}", path.display()))?;
    toml::from_str(&input)
        .map_err(|error| format!("failed to parse proxy {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::ProxyProtocol;
    use tempfile::TempDir;

    fn sample(id: &str, name: &str, host: &str) -> ProxyProfile {
        ProxyProfile {
            id: id.to_owned(),
            name: name.to_owned(),
            plugin_id: None,
            protocol: ProxyProtocol::Socks5,
            host: host.to_owned(),
            port: 1080,
            username: Some("alice".to_owned()),
            resolve_dns_by_proxy: true,
            password_secret_key: Some(format!("secret-{id}")),
        }
    }

    #[test]
    fn save_load_round_trip_and_cleans_up_deleted_entries() {
        let temp = TempDir::new().expect("tempdir");
        let mut catalog = ProxyCatalog::new(temp.path().join(PROXIES_DIR_NAME));
        catalog.replace_from_map(BTreeMap::from([
            (
                "proxy-1".to_owned(),
                sample("proxy-1", "Corp SOCKS", "127.0.0.1"),
            ),
            (
                "proxy-2".to_owned(),
                sample("proxy-2", "Lab HTTP", "10.0.0.2"),
            ),
        ]));
        catalog.write_all().expect("write");

        assert!(temp.path().join("proxies/Corp SOCKS.toml").exists());
        assert!(temp.path().join("proxies/Lab HTTP.toml").exists());

        let (loaded, warnings) = ProxyCatalog::load(temp.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.to_map(), catalog.to_map());

        // Deleting one entry removes its file from proxies/.
        let mut updated = loaded.into_map();
        updated.remove("proxy-1");
        let mut catalog2 = ProxyCatalog::new(temp.path().join(PROXIES_DIR_NAME));
        catalog2.replace_from_map(updated);
        catalog2.write_all().expect("rewrite");

        assert!(!temp.path().join("proxies/Corp SOCKS.toml").exists());
        assert!(temp.path().join("proxies/Lab HTTP.toml").exists());
        let (reloaded, warnings) = ProxyCatalog::load(temp.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(reloaded.to_map().len(), 1);
        assert!(reloaded.to_map().contains_key("proxy-2"));
    }

    #[test]
    fn disambiguates_colliding_display_names_without_data_loss() {
        let temp = TempDir::new().expect("tempdir");
        let mut catalog = ProxyCatalog::new(temp.path().join(PROXIES_DIR_NAME));
        catalog.replace_from_map(BTreeMap::from([
            (
                "proxy-1".to_owned(),
                sample("proxy-1", "Corp Proxy", "10.0.0.1"),
            ),
            (
                "proxy-2".to_owned(),
                sample("proxy-2", "corp proxy", "10.0.0.2"),
            ),
        ]));
        catalog.write_all().expect("write");

        let (loaded, warnings) = ProxyCatalog::load(temp.path());
        assert!(warnings.is_empty(), "{warnings:?}");
        let map = loaded.into_map();
        assert_eq!(map.len(), 2);
        assert_eq!(map["proxy-1"].host, "10.0.0.1");
        assert_eq!(map["proxy-2"].host, "10.0.0.2");
    }
}
