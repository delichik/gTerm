//! Ordered SSH algorithm allowlists shared by every SSH transport.
//!
//! The catalog below describes the algorithms compiled into the libssh2 1.11.1
//! that `libssh2-sys` 0.3.3 builds for this workspace (OpenSSL crypto backend,
//! `LIBSSH2_HAVE_ZLIB`, MD5/RIPEMD and the legacy-cipher list enabled without
//! DSA: `LIBSSH2_DSA_ENABLE` is not defined, so `ssh-dss` is not compiled in).
//! libssh2 itself silently strips unknown names passed to
//! `libssh2_session_method_pref`, so we validate eagerly against this catalog
//! and never rely on a shorter fallback preference list.

use std::fmt;

use serde::{Deserialize, Serialize};
use ssh2::{MethodType, Session};

use crate::error::{SshError, SshErrorKind};

/// Modern default ordered KEX allowlist.
pub const DEFAULT_KEX_ALGORITHMS: &[&str] = &[
    "curve25519-sha256",
    "curve25519-sha256@libssh.org",
    "ecdh-sha2-nistp256",
    "ecdh-sha2-nistp384",
    "ecdh-sha2-nistp521",
    "diffie-hellman-group16-sha512",
    "diffie-hellman-group14-sha256",
    "diffie-hellman-group-exchange-sha256",
];

/// Modern default ordered host-key allowlist (plain keys followed by their
/// OpenSSH certificate variants). Legacy-only `ssh-rsa` and `ssh-dss` (not
/// compiled into this build) are intentionally absent.
pub const DEFAULT_HOST_KEY_ALGORITHMS: &[&str] = &[
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "rsa-sha2-512",
    "rsa-sha2-256",
    "ssh-ed25519-cert-v01@openssh.com",
    "ecdsa-sha2-nistp256-cert-v01@openssh.com",
    "ecdsa-sha2-nistp384-cert-v01@openssh.com",
    "ecdsa-sha2-nistp521-cert-v01@openssh.com",
    "rsa-sha2-512-cert-v01@openssh.com",
    "rsa-sha2-256-cert-v01@openssh.com",
];

/// Modern default ordered cipher allowlist (used for both directions).
pub const DEFAULT_CIPHER_ALGORITHMS: &[&str] = &[
    "chacha20-poly1305@openssh.com",
    "aes256-gcm@openssh.com",
    "aes128-gcm@openssh.com",
    "aes256-ctr",
    "aes192-ctr",
    "aes128-ctr",
];

/// Modern default ordered MAC allowlist (used for both directions).
pub const DEFAULT_MAC_ALGORITHMS: &[&str] = &[
    "hmac-sha2-512",
    "hmac-sha2-512-etm@openssh.com",
    "hmac-sha2-256",
    "hmac-sha2-256-etm@openssh.com",
];

/// Modern default compression allowlist: compression stays disabled.
pub const DEFAULT_COMPRESSION_ALGORITHMS: &[&str] = &["none"];

/// Returns the modern default ordered allowlist for `category`.
pub fn default_algorithms(category: SshAlgorithmCategory) -> &'static [&'static str] {
    match category {
        SshAlgorithmCategory::Kex => DEFAULT_KEX_ALGORITHMS,
        SshAlgorithmCategory::HostKey => DEFAULT_HOST_KEY_ALGORITHMS,
        SshAlgorithmCategory::Cipher => DEFAULT_CIPHER_ALGORITHMS,
        SshAlgorithmCategory::Mac => DEFAULT_MAC_ALGORITHMS,
        SshAlgorithmCategory::Compression => DEFAULT_COMPRESSION_ALGORITHMS,
    }
}

/// One of the five SSH algorithm categories with an ordered allowlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SshAlgorithmCategory {
    Kex,
    HostKey,
    Cipher,
    Mac,
    Compression,
}

impl SshAlgorithmCategory {
    /// All categories in the fixed order used by validation, UI, and logs.
    pub const ALL: [Self; 5] = [
        Self::Kex,
        Self::HostKey,
        Self::Cipher,
        Self::Mac,
        Self::Compression,
    ];

    /// Stable zero-based index (also the order in [`Self::ALL`]).
    pub const fn index(self) -> usize {
        match self {
            Self::Kex => 0,
            Self::HostKey => 1,
            Self::Cipher => 2,
            Self::Mac => 3,
            Self::Compression => 4,
        }
    }

    /// Alias for [`Self::index`].
    pub const fn idx(self) -> usize {
        self.index()
    }

    /// Stable machine-readable name, matching the serialized policy field.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kex => "kex",
            Self::HostKey => "host_key",
            Self::Cipher => "cipher",
            Self::Mac => "mac",
            Self::Compression => "compression",
        }
    }

    /// Human-readable label for UI and error messages.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Kex => "KEX",
            Self::HostKey => "Host key",
            Self::Cipher => "Cipher",
            Self::Mac => "MAC",
            Self::Compression => "Compression",
        }
    }

    /// Parses the stable machine-readable name (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL
            .into_iter()
            .find(|category| category.name().eq_ignore_ascii_case(name))
    }

    /// Method type used for a pre-handshake `supported_algs` probe.
    fn probe_method_type(self) -> MethodType {
        match self {
            Self::Kex => MethodType::Kex,
            Self::HostKey => MethodType::HostKey,
            Self::Cipher => MethodType::CryptCs,
            Self::Mac => MethodType::MacCs,
            Self::Compression => MethodType::CompCs,
        }
    }

    /// libssh2 method types for this category, both directions where separate.
    ///
    /// Cipher and MAC must be set on both the client-to-server (`*Cs`) and
    /// server-to-client (`*Sc`) sides; compression does the same.
    fn method_types(self) -> &'static [(MethodType, &'static str)] {
        match self {
            Self::Kex => &[(MethodType::Kex, "client->server")],
            Self::HostKey => &[(MethodType::HostKey, "client->server")],
            Self::Cipher => &[
                (MethodType::CryptCs, "client->server"),
                (MethodType::CryptSc, "server->client"),
            ],
            Self::Mac => &[
                (MethodType::MacCs, "client->server"),
                (MethodType::MacSc, "server->client"),
            ],
            Self::Compression => &[
                (MethodType::CompCs, "client->server"),
                (MethodType::CompSc, "server->client"),
            ],
        }
    }
}

/// One algorithm supported by the compiled libssh2 build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SshAlgorithmInfo {
    pub name: &'static str,
    /// Compatibility-only (not enabled by the modern default policy).
    pub legacy: bool,
}

impl SshAlgorithmInfo {
    /// Catalog entry name; also suitable as a UI label.
    pub const fn label(&self) -> &'static str {
        self.name
    }
}

/// Static, ordered catalog of algorithms compiled into this build's libssh2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SshAlgorithmCatalog {
    pub kex: &'static [SshAlgorithmInfo],
    pub host_key: &'static [SshAlgorithmInfo],
    pub cipher: &'static [SshAlgorithmInfo],
    pub mac: &'static [SshAlgorithmInfo],
    pub compression: &'static [SshAlgorithmInfo],
}

impl Default for SshAlgorithmCatalog {
    fn default() -> Self {
        supported_algorithm_catalog()
    }
}

impl SshAlgorithmCatalog {
    /// Ordered entries for one category (modern first, legacy entries after).
    pub fn all(&self, category: SshAlgorithmCategory) -> &'static [SshAlgorithmInfo] {
        match category {
            SshAlgorithmCategory::Kex => self.kex,
            SshAlgorithmCategory::HostKey => self.host_key,
            SshAlgorithmCategory::Cipher => self.cipher,
            SshAlgorithmCategory::Mac => self.mac,
            SshAlgorithmCategory::Compression => self.compression,
        }
    }

    /// Ordered names for one category.
    pub fn supported_names(&self, category: SshAlgorithmCategory) -> Vec<&'static str> {
        self.all(category).iter().map(|info| info.name).collect()
    }

    /// Looks up one algorithm entry by exact name.
    pub fn info(&self, category: SshAlgorithmCategory, name: &str) -> Option<SshAlgorithmInfo> {
        self.all(category)
            .iter()
            .copied()
            .find(|info| info.name == name)
    }

    /// Whether `name` is compiled into this build for `category`.
    pub fn contains(&self, category: SshAlgorithmCategory, name: &str) -> bool {
        self.info(category, name).is_some()
    }
}

const fn modern(name: &'static str) -> SshAlgorithmInfo {
    SshAlgorithmInfo {
        name,
        legacy: false,
    }
}

const fn legacy(name: &'static str) -> SshAlgorithmInfo {
    SshAlgorithmInfo { name, legacy: true }
}

static KEX_CATALOG: &[SshAlgorithmInfo] = &[
    modern("curve25519-sha256"),
    modern("curve25519-sha256@libssh.org"),
    modern("ecdh-sha2-nistp256"),
    modern("ecdh-sha2-nistp384"),
    modern("ecdh-sha2-nistp521"),
    modern("diffie-hellman-group16-sha512"),
    modern("diffie-hellman-group14-sha256"),
    modern("diffie-hellman-group-exchange-sha256"),
    legacy("diffie-hellman-group18-sha512"),
    legacy("diffie-hellman-group14-sha1"),
    legacy("diffie-hellman-group1-sha1"),
    legacy("diffie-hellman-group-exchange-sha1"),
];

static HOST_KEY_CATALOG: &[SshAlgorithmInfo] = &[
    modern("ssh-ed25519"),
    modern("ecdsa-sha2-nistp256"),
    modern("ecdsa-sha2-nistp384"),
    modern("ecdsa-sha2-nistp521"),
    modern("rsa-sha2-512"),
    modern("rsa-sha2-256"),
    modern("ssh-ed25519-cert-v01@openssh.com"),
    modern("ecdsa-sha2-nistp256-cert-v01@openssh.com"),
    modern("ecdsa-sha2-nistp384-cert-v01@openssh.com"),
    modern("ecdsa-sha2-nistp521-cert-v01@openssh.com"),
    modern("rsa-sha2-512-cert-v01@openssh.com"),
    modern("rsa-sha2-256-cert-v01@openssh.com"),
    legacy("ssh-rsa"),
    legacy("ssh-rsa-cert-v01@openssh.com"),
];

static CIPHER_CATALOG: &[SshAlgorithmInfo] = &[
    modern("chacha20-poly1305@openssh.com"),
    modern("aes256-gcm@openssh.com"),
    modern("aes128-gcm@openssh.com"),
    modern("aes256-ctr"),
    modern("aes192-ctr"),
    modern("aes128-ctr"),
    legacy("aes128-cbc"),
    legacy("aes192-cbc"),
    legacy("aes256-cbc"),
    // libssh2's legacy alias of aes256-cbc (same key size); listed in its
    // runtime cipher table, so it must be selectable here too.
    legacy("rijndael-cbc@lysator.liu.se"),
    legacy("blowfish-cbc"),
    legacy("arcfour128"),
    legacy("arcfour"),
    legacy("cast128-cbc"),
    legacy("3des-cbc"),
];

static MAC_CATALOG: &[SshAlgorithmInfo] = &[
    modern("hmac-sha2-512"),
    modern("hmac-sha2-512-etm@openssh.com"),
    modern("hmac-sha2-256"),
    modern("hmac-sha2-256-etm@openssh.com"),
    legacy("hmac-sha1"),
    legacy("hmac-sha1-etm@openssh.com"),
    legacy("hmac-sha1-96"),
    legacy("hmac-md5"),
    legacy("hmac-md5-96"),
    legacy("hmac-ripemd160"),
    legacy("hmac-ripemd160@openssh.com"),
];

static COMPRESSION_CATALOG: &[SshAlgorithmInfo] = &[
    modern("none"),
    // Compression is opt-in compatibility behavior, never part of the modern
    // default. `zlib` (immediate, pre-auth) is deprecated; `zlib@openssh.com`
    // (delayed) is still understood by OpenSSH but disabled by default. Both
    // are flagged legacy so UI can warn before enabling them.
    legacy("zlib"),
    legacy("zlib@openssh.com"),
];

/// Catalog of algorithms compiled into the current libssh2 1.11.1 build.
///
/// KEX omits `ext-info-c` / `kex-strict-c-v00@openssh.com`: libssh2 appends
/// those protocol extension markers itself inside `method_pref`. Host keys
/// omit `ssh-dss` (DSA is disabled in this build); ciphers include libssh2's
/// legacy `rijndael-cbc@lysator.liu.se` alias of AES-256-CBC.
pub fn supported_algorithm_catalog() -> SshAlgorithmCatalog {
    SshAlgorithmCatalog {
        kex: KEX_CATALOG,
        host_key: HOST_KEY_CATALOG,
        cipher: CIPHER_CATALOG,
        mac: MAC_CATALOG,
        compression: COMPRESSION_CATALOG,
    }
}

/// Per-connection ordered SSH algorithm allowlists (never empty, never dups).
///
/// Each field is an *allowlist*: only the listed algorithms may be negotiated,
/// in the listed preference order. Missing fields when deserializing fall back
/// to the modern default for that field; explicit empty arrays stay empty and
/// are rejected by [`Self::validate_against`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshAlgorithmPolicy {
    #[serde(default = "default_kex")]
    pub kex: Vec<String>,
    #[serde(default = "default_host_key")]
    pub host_key: Vec<String>,
    #[serde(default = "default_cipher")]
    pub cipher: Vec<String>,
    #[serde(default = "default_mac")]
    pub mac: Vec<String>,
    #[serde(default = "default_compression")]
    pub compression: Vec<String>,
}

fn default_names(category: SshAlgorithmCategory) -> Vec<String> {
    default_algorithms(category)
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

fn default_kex() -> Vec<String> {
    default_names(SshAlgorithmCategory::Kex)
}

fn default_host_key() -> Vec<String> {
    default_names(SshAlgorithmCategory::HostKey)
}

fn default_cipher() -> Vec<String> {
    default_names(SshAlgorithmCategory::Cipher)
}

fn default_mac() -> Vec<String> {
    default_names(SshAlgorithmCategory::Mac)
}

fn default_compression() -> Vec<String> {
    default_names(SshAlgorithmCategory::Compression)
}

impl Default for SshAlgorithmPolicy {
    fn default() -> Self {
        Self {
            kex: default_kex(),
            host_key: default_host_key(),
            cipher: default_cipher(),
            mac: default_mac(),
            compression: default_compression(),
        }
    }
}

impl SshAlgorithmPolicy {
    /// Ordered allowlist for one category.
    pub fn algorithms(&self, category: SshAlgorithmCategory) -> &[String] {
        match category {
            SshAlgorithmCategory::Kex => &self.kex,
            SshAlgorithmCategory::HostKey => &self.host_key,
            SshAlgorithmCategory::Cipher => &self.cipher,
            SshAlgorithmCategory::Mac => &self.mac,
            SshAlgorithmCategory::Compression => &self.compression,
        }
    }

    /// Mutable allowlist for one category.
    pub fn algorithms_mut(&mut self, category: SshAlgorithmCategory) -> &mut Vec<String> {
        match category {
            SshAlgorithmCategory::Kex => &mut self.kex,
            SshAlgorithmCategory::HostKey => &mut self.host_key,
            SshAlgorithmCategory::Cipher => &mut self.cipher,
            SshAlgorithmCategory::Mac => &mut self.mac,
            SshAlgorithmCategory::Compression => &mut self.compression,
        }
    }

    /// Comma-separated preference string in the user's exact order.
    pub fn preference_string(&self, category: SshAlgorithmCategory) -> String {
        self.algorithms(category).join(",")
    }

    /// Strictly validates every allowlist against `catalog`.
    ///
    /// Empty lists, empty names, duplicate names, and names outside `catalog`
    /// are errors with the category and algorithm name; nothing is filtered or
    /// filled with defaults.
    pub fn validate_against(&self, catalog: &SshAlgorithmCatalog) -> Result<(), SshAlgorithmError> {
        for category in SshAlgorithmCategory::ALL {
            let allowed = catalog.all(category);
            let algorithms = self.algorithms(category);
            if algorithms.is_empty() {
                return Err(SshAlgorithmError::EmptyList { category });
            }
            for (index, name) in algorithms.iter().enumerate() {
                if name.trim().is_empty() {
                    return Err(SshAlgorithmError::EmptyName { category, index });
                }
                if algorithms[..index].iter().any(|previous| previous == name) {
                    return Err(SshAlgorithmError::Duplicate {
                        category,
                        name: name.clone(),
                    });
                }
                if !allowed.iter().any(|info| info.name == name.as_str()) {
                    return Err(SshAlgorithmError::Unsupported {
                        category,
                        name: name.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Validates against the catalog compiled into this build.
    pub fn validate_runtime(&self) -> Result<(), SshAlgorithmError> {
        self.validate_against(&supported_algorithm_catalog())
    }
}

/// Validation failure for an [`SshAlgorithmPolicy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAlgorithmError {
    EmptyList {
        category: SshAlgorithmCategory,
    },
    EmptyName {
        category: SshAlgorithmCategory,
        index: usize,
    },
    Duplicate {
        category: SshAlgorithmCategory,
        name: String,
    },
    Unsupported {
        category: SshAlgorithmCategory,
        name: String,
    },
}

impl SshAlgorithmError {
    pub const fn category(&self) -> SshAlgorithmCategory {
        match self {
            Self::EmptyList { category }
            | Self::EmptyName { category, .. }
            | Self::Duplicate { category, .. }
            | Self::Unsupported { category, .. } => *category,
        }
    }

    pub fn algorithm(&self) -> Option<&str> {
        match self {
            Self::Duplicate { name, .. } | Self::Unsupported { name, .. } => Some(name.as_str()),
            Self::EmptyList { .. } | Self::EmptyName { .. } => None,
        }
    }
}

impl fmt::Display for SshAlgorithmError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyList { category } => write!(
                formatter,
                "SSH {} algorithm list must not be empty",
                category.label()
            ),
            Self::EmptyName { category, index } => write!(
                formatter,
                "SSH {} algorithm name at position {} must not be empty",
                category.label(),
                index + 1
            ),
            Self::Duplicate { category, name } => write!(
                formatter,
                "SSH {} algorithm \"{name}\" is listed more than once",
                category.label()
            ),
            Self::Unsupported { category, name } => write!(
                formatter,
                "SSH {} algorithm \"{name}\" is not supported by this build",
                category.label()
            ),
        }
    }
}

impl std::error::Error for SshAlgorithmError {}

/// libssh2 KEX negotiation-extension markers (not selectable algorithms).
fn is_libssh2_kex_extension(name: &str) -> bool {
    name.starts_with("ext-info-") || name.starts_with("kex-strict-")
}

/// Queries the linked libssh2 runtime for the algorithms it reports for
/// `category` on a fresh, unconnected session.
///
/// `ssh2::Session::supported_algs` only reads libssh2's static method tables,
/// so it works before `set_tcp_stream` / `handshake` and never opens a socket.
/// For [`SshAlgorithmCategory::Compression`] this enables the probe session's
/// compression flag first, otherwise libssh2 would report only `none` even
/// though `zlib` / `zlib@openssh.com` are compiled in. KEX protocol extension
/// markers (`ext-info-*`, `kex-strict-*`) are filtered out. The result is
/// returned in the modern-first order of [`supported_algorithm_catalog`] (any
/// runtime-only name absent from the static catalog is appended at the end),
/// so a picker can render it directly. The static catalog function itself
/// stays the authoritative ordered list for validation and diagnostics.
///
/// If libssh2 cannot allocate a probe session or rejects the query this
/// returns an [`SshError`]; callers that only need a picker can then fall back
/// to [`supported_algorithm_catalog`].
pub fn inspect_runtime_supported(
    category: SshAlgorithmCategory,
) -> Result<Vec<&'static str>, SshError> {
    let session = Session::new().map_err(|error| {
        SshError::new(
            SshErrorKind::Configuration,
            format!(
                "failed to create an SSH session to inspect supported {} algorithms: {error}",
                category.label()
            ),
        )
    })?;
    if category == SshAlgorithmCategory::Compression {
        // libssh2 exposes zlib methods only when the session compression flag
        // is set; the probe session is dropped after this query.
        session.set_compress(true);
    }
    let mut supported = session
        .supported_algs(category.probe_method_type())
        .map_err(|error| {
            SshError::new(
                SshErrorKind::Unsupported,
                format!(
                    "failed to query supported SSH {} algorithms from libssh2: {error}",
                    category.label()
                ),
            )
        })?;
    if category == SshAlgorithmCategory::Kex {
        supported.retain(|name| !is_libssh2_kex_extension(name));
    }
    let catalog = supported_algorithm_catalog();
    let mut ordered = Vec::with_capacity(supported.len());
    for name in catalog.supported_names(category) {
        if supported.contains(&name) {
            ordered.push(name);
        }
    }
    for name in supported {
        if !ordered.contains(&name) {
            ordered.push(name);
        }
    }
    Ok(ordered)
}

fn verify_runtime_names(
    session: &Session,
    policy: &SshAlgorithmPolicy,
    category: SshAlgorithmCategory,
) -> Result<(), SshError> {
    let supported = session
        .supported_algs(category.probe_method_type())
        .map_err(|error| {
            SshError::new(
                SshErrorKind::Configuration,
                format!(
                    "failed to query supported SSH {} algorithms from libssh2 before handshake: {error}",
                    category.label()
                ),
            )
        })?;
    for name in policy.algorithms(category) {
        if !supported.contains(&name.as_str()) {
            return Err(SshError::new(
                SshErrorKind::Configuration,
                format!(
                    "SSH {} algorithm \"{name}\" is not supported by the linked libssh2 runtime",
                    category.label()
                ),
            ));
        }
    }
    Ok(())
}

/// Strictly validates and applies `policy` to `session` before the handshake.
///
/// Validation happens against the static catalog first (empty / empty-name /
/// duplicate / unsupported names all fail), then each requested name is
/// checked against the runtime's `supported_algs` result so libssh2 can never
/// silently strip a name and fall back to its own defaults. The allowlists are
/// passed to `method_pref` verbatim in the user's order:
///
/// * KEX -> `MethodType::Kex`
/// * host keys -> `MethodType::HostKey`
/// * ciphers -> `CryptCs` **and** `CryptSc` with the same ordered list
/// * MACs -> `MacCs` **and** `MacSc` with the same ordered list
/// * compression -> `CompCs` **and** `CompSc`; `set_compress(true)` is set
///   first whenever the list contains anything other than only `none`
///   (libssh2 only exposes zlib methods while that flag is on)
///
/// Errors are [`SshErrorKind::Configuration`] and must abort the connection
/// before `handshake`; this function never retries a shorter list.
pub fn apply_algorithm_preferences(
    session: &Session,
    policy: &SshAlgorithmPolicy,
) -> Result<(), SshError> {
    policy.validate_runtime().map_err(|error| {
        SshError::configuration(format!(
            "invalid SSH algorithm allowlist before handshake: {error}"
        ))
    })?;

    let enable_compression = policy
        .compression
        .iter()
        .any(|name| name.as_str() != "none");
    // Must happen before CompCs/CompSc method_pref and before the runtime probe:
    // libssh2's `_libssh2_comp_methods` returns only `none` while this flag is
    // false, which would strip zlib names as unsupported.
    session.set_compress(enable_compression);

    for category in SshAlgorithmCategory::ALL {
        verify_runtime_names(session, policy, category)?;
    }

    for category in SshAlgorithmCategory::ALL {
        let prefs = policy.preference_string(category);
        for (method_type, direction) in category.method_types() {
            session
                .method_pref(*method_type, &prefs)
                .map_err(|error| {
                    SshError::new(
                        SshErrorKind::Configuration,
                        format!(
                            "failed to apply SSH {} algorithm allowlist ({direction}) [{prefs}] before handshake: {error}",
                            category.label()
                        ),
                    )
                })?;
        }
    }

    tracing::debug!(
        target: "yshell::ssh",
        kex = %policy.preference_string(SshAlgorithmCategory::Kex),
        host_key = %policy.preference_string(SshAlgorithmCategory::HostKey),
        cipher = %policy.preference_string(SshAlgorithmCategory::Cipher),
        mac = %policy.preference_string(SshAlgorithmCategory::Mac),
        compression = %policy.preference_string(SshAlgorithmCategory::Compression),
        compression_enabled = enable_compression,
        "applied ordered SSH algorithm allowlists before handshake"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn default_policy_equals_the_required_modern_lists() {
        let policy = SshAlgorithmPolicy::default();
        assert_eq!(policy.kex, strings(DEFAULT_KEX_ALGORITHMS));
        assert_eq!(policy.host_key, strings(DEFAULT_HOST_KEY_ALGORITHMS));
        assert_eq!(policy.cipher, strings(DEFAULT_CIPHER_ALGORITHMS));
        assert_eq!(policy.mac, strings(DEFAULT_MAC_ALGORITHMS));
        assert_eq!(policy.compression, vec!["none".to_owned()]);

        assert_eq!(
            policy.kex,
            vec![
                "curve25519-sha256",
                "curve25519-sha256@libssh.org",
                "ecdh-sha2-nistp256",
                "ecdh-sha2-nistp384",
                "ecdh-sha2-nistp521",
                "diffie-hellman-group16-sha512",
                "diffie-hellman-group14-sha256",
                "diffie-hellman-group-exchange-sha256",
            ]
        );
        assert_eq!(
            policy.host_key,
            vec![
                "ssh-ed25519",
                "ecdsa-sha2-nistp256",
                "ecdsa-sha2-nistp384",
                "ecdsa-sha2-nistp521",
                "rsa-sha2-512",
                "rsa-sha2-256",
                "ssh-ed25519-cert-v01@openssh.com",
                "ecdsa-sha2-nistp256-cert-v01@openssh.com",
                "ecdsa-sha2-nistp384-cert-v01@openssh.com",
                "ecdsa-sha2-nistp521-cert-v01@openssh.com",
                "rsa-sha2-512-cert-v01@openssh.com",
                "rsa-sha2-256-cert-v01@openssh.com",
            ]
        );
        assert_eq!(
            policy.cipher,
            vec![
                "chacha20-poly1305@openssh.com",
                "aes256-gcm@openssh.com",
                "aes128-gcm@openssh.com",
                "aes256-ctr",
                "aes192-ctr",
                "aes128-ctr",
            ]
        );
        assert_eq!(
            policy.mac,
            vec![
                "hmac-sha2-512",
                "hmac-sha2-512-etm@openssh.com",
                "hmac-sha2-256",
                "hmac-sha2-256-etm@openssh.com",
            ]
        );
        assert!(!policy
            .host_key
            .iter()
            .any(|name| name == "ssh-rsa" || name == "ssh-dss"));
        assert!(policy
            .host_key
            .iter()
            .any(|name| name == "ssh-ed25519-cert-v01@openssh.com"));
        assert_eq!(policy.compression, vec!["none".to_owned()]);
        assert!(policy.validate_runtime().is_ok());
    }

    #[test]
    fn catalog_is_non_empty_duplicate_free_and_modern_first() {
        let catalog = supported_algorithm_catalog();
        let defaults = SshAlgorithmPolicy::default();
        for category in SshAlgorithmCategory::ALL {
            let entries = catalog.all(category);
            assert!(
                !entries.is_empty(),
                "{category:?} catalog must not be empty"
            );
            let mut seen = HashSet::new();
            for entry in entries {
                assert!(
                    seen.insert(entry.name),
                    "duplicate catalog entry {} in {category:?}",
                    entry.name
                );
            }
            let first_legacy = entries.iter().position(|entry| entry.legacy);
            let last_modern = entries.iter().rposition(|entry| !entry.legacy);
            if let (Some(first_legacy), Some(last_modern)) = (first_legacy, last_modern) {
                assert!(
                    last_modern < first_legacy,
                    "{category:?} catalog must list modern entries before legacy entries"
                );
            }
            for name in defaults.algorithms(category) {
                let entry = catalog
                    .info(category, name)
                    .unwrap_or_else(|| panic!("default {name} missing from {category:?} catalog"));
                assert!(
                    !entry.legacy,
                    "default {name} must not be legacy in {category:?}"
                );
            }
            for name in defaults.algorithms(category) {
                assert!(catalog.contains(category, name));
            }
        }
    }

    #[test]
    fn catalog_counts_and_legacy_markers_match_libssh2_1_11_1() {
        let catalog = supported_algorithm_catalog();
        assert_eq!(catalog.kex.len(), 12);
        assert_eq!(catalog.host_key.len(), 14);
        assert_eq!(catalog.cipher.len(), 15);
        assert_eq!(catalog.mac.len(), 11);
        assert_eq!(catalog.compression.len(), 3);

        // libssh2 1.11.1 builds without `LIBSSH2_DSA_ENABLE`, so DSA host keys
        // never appear in the runtime method table or this catalog.
        for name in ["ssh-dss", "ssh-dss-cert-v01@openssh.com"] {
            assert!(
                !catalog.contains(SshAlgorithmCategory::HostKey, name),
                "{name} must not be listed for this build"
            );
        }

        for name in [
            "ext-info-c",
            "ext-info-s",
            "kex-strict-c-v00@openssh.com",
            "kex-strict-s-v00@openssh.com",
        ] {
            assert!(!catalog.contains(SshAlgorithmCategory::Kex, name));
        }

        let legacy_expectations = [
            (SshAlgorithmCategory::HostKey, "ssh-rsa"),
            (
                SshAlgorithmCategory::HostKey,
                "ssh-rsa-cert-v01@openssh.com",
            ),
            (SshAlgorithmCategory::Cipher, "aes128-cbc"),
            (SshAlgorithmCategory::Cipher, "aes192-cbc"),
            (SshAlgorithmCategory::Cipher, "aes256-cbc"),
            (SshAlgorithmCategory::Cipher, "rijndael-cbc@lysator.liu.se"),
            (SshAlgorithmCategory::Cipher, "blowfish-cbc"),
            (SshAlgorithmCategory::Cipher, "arcfour128"),
            (SshAlgorithmCategory::Cipher, "arcfour"),
            (SshAlgorithmCategory::Cipher, "cast128-cbc"),
            (SshAlgorithmCategory::Cipher, "3des-cbc"),
            (SshAlgorithmCategory::Mac, "hmac-sha1"),
            (SshAlgorithmCategory::Mac, "hmac-sha1-etm@openssh.com"),
            (SshAlgorithmCategory::Mac, "hmac-sha1-96"),
            (SshAlgorithmCategory::Mac, "hmac-md5"),
            (SshAlgorithmCategory::Mac, "hmac-md5-96"),
            (SshAlgorithmCategory::Mac, "hmac-ripemd160"),
            (SshAlgorithmCategory::Mac, "hmac-ripemd160@openssh.com"),
            (SshAlgorithmCategory::Compression, "zlib"),
            (SshAlgorithmCategory::Compression, "zlib@openssh.com"),
        ];
        for (category, name) in legacy_expectations {
            let entry = catalog
                .info(category, name)
                .unwrap_or_else(|| panic!("missing legacy catalog entry {name}"));
            assert!(entry.legacy, "{name} must be marked legacy");
        }
        assert!(
            !catalog
                .info(SshAlgorithmCategory::Compression, "none")
                .unwrap()
                .legacy
        );
    }

    #[test]
    fn category_metadata_and_names_are_stable() {
        assert_eq!(SshAlgorithmCategory::ALL.len(), 5);
        assert_eq!(SshAlgorithmCategory::Kex.index(), 0);
        assert_eq!(SshAlgorithmCategory::HostKey.index(), 1);
        assert_eq!(SshAlgorithmCategory::Cipher.index(), 2);
        assert_eq!(SshAlgorithmCategory::Mac.index(), 3);
        assert_eq!(SshAlgorithmCategory::Compression.index(), 4);
        assert_eq!(SshAlgorithmCategory::Kex.name(), "kex");
        assert_eq!(SshAlgorithmCategory::HostKey.name(), "host_key");
        assert_eq!(SshAlgorithmCategory::Cipher.name(), "cipher");
        assert_eq!(SshAlgorithmCategory::Mac.name(), "mac");
        assert_eq!(SshAlgorithmCategory::Compression.name(), "compression");
        for category in SshAlgorithmCategory::ALL {
            assert_eq!(
                SshAlgorithmCategory::from_name(category.name()),
                Some(category)
            );
            assert!(!category.label().is_empty());
        }
        assert_eq!(SshAlgorithmCategory::from_name("unknown"), None);
    }

    #[test]
    fn validation_rejects_empty_lists_without_filling_defaults() {
        for category in SshAlgorithmCategory::ALL {
            let mut policy = SshAlgorithmPolicy::default();
            policy.algorithms_mut(category).clear();
            let error = policy
                .validate_against(&supported_algorithm_catalog())
                .unwrap_err();
            assert_eq!(error, SshAlgorithmError::EmptyList { category });
            assert_eq!(error.category(), category);
            assert_eq!(error.algorithm(), None);
            let message = error.to_string();
            assert!(message.contains(category.label()));
            assert!(message.contains("must not be empty"), "{message}");
            assert!(policy.algorithms(category).is_empty());
            assert_eq!(policy.validate_runtime().unwrap_err(), error);
        }
    }

    #[test]
    fn validation_rejects_empty_names_with_category_and_position() {
        let policy = SshAlgorithmPolicy {
            mac: vec!["hmac-sha2-512".to_owned(), "   ".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        let error = policy
            .validate_against(&supported_algorithm_catalog())
            .unwrap_err();
        assert_eq!(
            error,
            SshAlgorithmError::EmptyName {
                category: SshAlgorithmCategory::Mac,
                index: 1,
            }
        );
        let message = error.to_string();
        assert!(message.contains("MAC"), "{message}");
        assert!(message.contains("position 2"), "{message}");
        assert!(message.contains("must not be empty"), "{message}");
    }

    #[test]
    fn validation_rejects_duplicate_names_with_category_and_name() {
        let policy = SshAlgorithmPolicy {
            cipher: vec!["aes256-ctr".to_owned(), "aes256-ctr".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        let error = policy
            .validate_against(&supported_algorithm_catalog())
            .unwrap_err();
        assert_eq!(
            error,
            SshAlgorithmError::Duplicate {
                category: SshAlgorithmCategory::Cipher,
                name: "aes256-ctr".to_owned(),
            }
        );
        assert_eq!(error.algorithm(), Some("aes256-ctr"));
        let message = error.to_string();
        assert!(message.contains("Cipher"), "{message}");
        assert!(message.contains("aes256-ctr"), "{message}");
        assert!(message.contains("more than once"), "{message}");
    }

    #[test]
    fn validation_rejects_unsupported_names_with_stable_message() {
        let policy = SshAlgorithmPolicy {
            kex: vec!["foo".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        let error = policy
            .validate_against(&supported_algorithm_catalog())
            .unwrap_err();
        assert_eq!(
            error,
            SshAlgorithmError::Unsupported {
                category: SshAlgorithmCategory::Kex,
                name: "foo".to_owned(),
            }
        );
        assert_eq!(
            error.to_string(),
            "SSH KEX algorithm \"foo\" is not supported by this build"
        );
        assert_eq!(error.category(), SshAlgorithmCategory::Kex);
        assert_eq!(error.algorithm(), Some("foo"));

        let host_key_policy = SshAlgorithmPolicy {
            host_key: vec!["ssh-dss".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        let host_key_error = host_key_policy.validate_runtime().unwrap_err();
        assert_eq!(
            host_key_error,
            SshAlgorithmError::Unsupported {
                category: SshAlgorithmCategory::HostKey,
                name: "ssh-dss".to_owned(),
            }
        );
        assert!(host_key_error.to_string().contains("Host key"));
    }

    #[test]
    fn validation_accepts_explicit_legacy_compatibility_allowlists() {
        let policy = SshAlgorithmPolicy {
            kex: vec!["diffie-hellman-group14-sha1".to_owned()],
            host_key: vec!["ssh-rsa".to_owned()],
            cipher: vec![
                "aes128-cbc".to_owned(),
                "rijndael-cbc@lysator.liu.se".to_owned(),
            ],
            mac: vec!["hmac-sha1".to_owned()],
            compression: vec!["zlib@openssh.com".to_owned()],
        };
        assert!(policy.validate_runtime().is_ok());
    }

    #[test]
    fn preference_string_and_validation_keep_the_user_configured_order() {
        let policy = SshAlgorithmPolicy {
            kex: vec![
                "diffie-hellman-group14-sha256".to_owned(),
                "curve25519-sha256".to_owned(),
            ],
            host_key: vec![
                "ssh-ed25519".to_owned(),
                "ecdsa-sha2-nistp256".to_owned(),
                "rsa-sha2-256".to_owned(),
            ],
            cipher: vec![
                "aes128-ctr".to_owned(),
                "aes256-ctr".to_owned(),
                "aes128-gcm@openssh.com".to_owned(),
            ],
            mac: vec!["hmac-sha2-256".to_owned(), "hmac-sha2-512".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        assert!(policy.validate_runtime().is_ok());
        assert_eq!(
            policy.preference_string(SshAlgorithmCategory::Kex),
            "diffie-hellman-group14-sha256,curve25519-sha256"
        );
        assert_eq!(
            policy.preference_string(SshAlgorithmCategory::HostKey),
            "ssh-ed25519,ecdsa-sha2-nistp256,rsa-sha2-256"
        );
        assert_eq!(
            policy.preference_string(SshAlgorithmCategory::Cipher),
            "aes128-ctr,aes256-ctr,aes128-gcm@openssh.com"
        );
        assert_eq!(
            policy.preference_string(SshAlgorithmCategory::Mac),
            "hmac-sha2-256,hmac-sha2-512"
        );
        // Validation must not reorder or rewrite the configured lists.
        assert_eq!(policy.kex[0], "diffie-hellman-group14-sha256");
        assert_eq!(policy.cipher[0], "aes128-ctr");
        // The catalog itself stays modern-first.
        let catalog = supported_algorithm_catalog();
        assert_eq!(catalog.kex[0].name, "curve25519-sha256");
    }

    #[test]
    fn serde_roundtrip_uses_stable_field_names_and_keeps_order() {
        let policy = SshAlgorithmPolicy {
            kex: vec![
                "diffie-hellman-group14-sha256".to_owned(),
                "curve25519-sha256".to_owned(),
            ],
            host_key: vec!["ssh-ed25519".to_owned(), "rsa-sha2-512".to_owned()],
            cipher: vec!["aes256-ctr".to_owned(), "aes128-ctr".to_owned()],
            mac: vec!["hmac-sha2-256".to_owned()],
            compression: vec!["none".to_owned()],
        };

        let value = serde_json::to_value(&policy).expect("serialize algorithm policy");
        let object = value.as_object().expect("policy serializes as an object");
        assert_eq!(object.len(), 5);
        for field in ["kex", "host_key", "cipher", "mac", "compression"] {
            assert!(object.contains_key(field), "missing field {field}");
        }

        let roundtrip: SshAlgorithmPolicy =
            serde_json::from_value(value).expect("deserialize algorithm policy");
        assert_eq!(roundtrip, policy);
        assert_eq!(
            roundtrip.kex,
            vec![
                "diffie-hellman-group14-sha256".to_owned(),
                "curve25519-sha256".to_owned(),
            ]
        );
    }

    #[test]
    fn serde_missing_fields_fall_back_to_the_modern_defaults() {
        let defaults = SshAlgorithmPolicy::default();
        let partial: SshAlgorithmPolicy = serde_json::from_str(
            r#"{"kex":["diffie-hellman-group14-sha256","curve25519-sha256"]}"#,
        )
        .expect("deserialize partial policy");
        assert_eq!(
            partial.kex,
            vec![
                "diffie-hellman-group14-sha256".to_owned(),
                "curve25519-sha256".to_owned(),
            ]
        );
        assert_eq!(partial.host_key, defaults.host_key);
        assert_eq!(partial.cipher, defaults.cipher);
        assert_eq!(partial.mac, defaults.mac);
        assert_eq!(partial.compression, defaults.compression);

        let empty: SshAlgorithmPolicy =
            serde_json::from_str("{}").expect("deserialize empty policy object");
        assert_eq!(empty, defaults);

        // An explicit empty list is NOT replaced with defaults by serde; it is
        // rejected by validation instead.
        let explicit_empty: SshAlgorithmPolicy =
            serde_json::from_str(r#"{"kex":[]}"#).expect("deserialize explicit empty kex");
        assert!(explicit_empty.kex.is_empty());
        assert_eq!(
            explicit_empty.validate_runtime().unwrap_err(),
            SshAlgorithmError::EmptyList {
                category: SshAlgorithmCategory::Kex
            }
        );
    }

    #[test]
    fn runtime_inspection_works_without_a_handshake_and_covers_the_catalog() {
        let catalog = supported_algorithm_catalog();
        let defaults = SshAlgorithmPolicy::default();
        for category in SshAlgorithmCategory::ALL {
            let runtime =
                inspect_runtime_supported(category).expect("runtime algorithm inspection");
            assert!(
                !runtime.is_empty(),
                "{category:?} runtime list must not be empty"
            );
            for name in defaults.algorithms(category) {
                assert!(
                    runtime.contains(&name.as_str()),
                    "runtime lacks default {name} in {category:?}"
                );
            }
            for entry in catalog.all(category) {
                assert!(
                    runtime.contains(&entry.name),
                    "runtime lacks catalog entry {} in {category:?}",
                    entry.name
                );
            }
            assert_eq!(
                runtime,
                catalog.supported_names(category),
                "runtime {category:?} list must match the static catalog"
            );
        }

        let kex = inspect_runtime_supported(SshAlgorithmCategory::Kex).expect("kex inspection");
        assert_eq!(kex.first().copied(), Some("curve25519-sha256"));
        assert!(!kex.iter().any(|name| is_libssh2_kex_extension(name)));
        let host_key =
            inspect_runtime_supported(SshAlgorithmCategory::HostKey).expect("host key inspection");
        assert!(!host_key.contains(&"ssh-dss"));
        let cipher =
            inspect_runtime_supported(SshAlgorithmCategory::Cipher).expect("cipher inspection");
        assert!(cipher.contains(&"rijndael-cbc@lysator.liu.se"));
        let compression = inspect_runtime_supported(SshAlgorithmCategory::Compression)
            .expect("compression inspection");
        assert_eq!(compression, vec!["none", "zlib", "zlib@openssh.com"]);
        assert!(compression.contains(&"zlib"));
        assert!(compression.contains(&"zlib@openssh.com"));
        assert!(compression.contains(&"none"));
    }

    #[test]
    fn applying_the_default_policy_to_a_fresh_session_is_accepted_by_libssh2() {
        let session = Session::new().expect("fresh ssh2 session (no socket)");
        apply_algorithm_preferences(&session, &SshAlgorithmPolicy::default())
            .expect("libssh2 accepts the ordered default allowlists before handshake");
    }

    #[test]
    fn applying_compression_allowlists_works_in_both_directions_and_flags() {
        for compression in [
            vec!["none".to_owned()],
            vec!["zlib".to_owned()],
            vec!["zlib@openssh.com".to_owned()],
            vec!["none".to_owned(), "zlib@openssh.com".to_owned()],
        ] {
            let session = Session::new().expect("fresh ssh2 session (no socket)");
            let policy = SshAlgorithmPolicy {
                compression,
                ..SshAlgorithmPolicy::default()
            };
            apply_algorithm_preferences(&session, &policy)
                .unwrap_or_else(|error| panic!("compression policy rejected: {error}"));
        }
    }

    #[test]
    fn applying_an_invalid_policy_fails_before_any_preference_is_set() {
        let session = Session::new().expect("fresh ssh2 session (no socket)");

        let unsupported = SshAlgorithmPolicy {
            kex: vec!["not-a-real-kex".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        let error = apply_algorithm_preferences(&session, &unsupported).unwrap_err();
        assert_eq!(error.kind, SshErrorKind::Configuration);
        assert!(error.message.contains("KEX"));
        assert!(error.message.contains("not-a-real-kex"));
        assert!(error.message.contains("not supported"));

        let empty = SshAlgorithmPolicy {
            host_key: Vec::new(),
            ..SshAlgorithmPolicy::default()
        };
        let error = apply_algorithm_preferences(&session, &empty).unwrap_err();
        assert_eq!(error.kind, SshErrorKind::Configuration);
        assert!(error.message.contains("Host key"));
        assert!(error.message.contains("must not be empty"));

        let duplicate = SshAlgorithmPolicy {
            mac: vec!["hmac-sha2-256".to_owned(), "hmac-sha2-256".to_owned()],
            ..SshAlgorithmPolicy::default()
        };
        let error = apply_algorithm_preferences(&session, &duplicate).unwrap_err();
        assert_eq!(error.kind, SshErrorKind::Configuration);
        assert!(error.message.contains("MAC"));
        assert!(error.message.contains("hmac-sha2-256"));
        assert!(error.message.contains("more than once"));
    }
}
