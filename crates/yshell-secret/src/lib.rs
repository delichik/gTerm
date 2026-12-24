//! Secret-management boundary for YShell.
//!
//! Plaintext secrets are accepted only at the edge of this crate. Stored values
//! are encrypted in memory, resolved through opaque [`SecretRef`] identifiers,
//! and never exposed through `Display`/`Debug` formatting.

use std::{
    collections::HashMap,
    error::Error,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use keyring::Entry;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Opaque identifier for a credential stored outside normal configuration.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SecretRef(String);

impl SecretRef {
    /// Creates a new opaque secret reference.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the non-secret reference identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("SecretRef").field(&self.0).finish()
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Plaintext secret wrapper that redacts formatting output.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretString(REDACTED)")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

/// Persisted verifier for the optional application master password (D35).
///
/// The master password itself is never written to disk: only this one-way
/// fingerprint stands in for it when the user unlocks at startup. KDF/params
/// are intentionally minimal for this round (argon2/AEAD are tracked as
/// security debt in D-2); the verifier is versioned by [`Self::VERSION`] so a
/// later KDF upgrade can migrate the record.
///
/// Serialization stores the fingerprint as a 16-digit hex string: TOML cannot
/// represent the full `u64` range, and the same record must round-trip through
/// both TOML (tests/backups) and JSON (the app's `master-password.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MasterPasswordVerifier {
    /// Format version of the verifier record (bump when the KDF changes).
    version: u32,
    /// FNV-1a fingerprint of the master password.
    fingerprint: u64,
}

impl Serialize for MasterPasswordVerifier {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("MasterPasswordVerifier", 2)?;
        state.serialize_field("version", &self.version)?;
        state.serialize_field("fingerprint", &format!("{:016x}", self.fingerprint))?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for MasterPasswordVerifier {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Record {
            version: u32,
            fingerprint: String,
        }
        let record = Record::deserialize(deserializer)?;
        let fingerprint =
            u64::from_str_radix(record.fingerprint.trim(), 16).map_err(serde::de::Error::custom)?;
        Ok(Self {
            version: record.version,
            fingerprint,
        })
    }
}

impl MasterPasswordVerifier {
    /// Current verifier format version.
    pub const VERSION: u32 = 1;

    /// Minimum number of characters accepted for a **new** master password.
    pub const MIN_LEN: usize = 8;

    /// Builds a verifier from a plaintext master password.
    #[must_use]
    pub fn from_password(password: &str) -> Self {
        Self {
            version: Self::VERSION,
            fingerprint: fingerprint(password.as_bytes()),
        }
    }

    /// Returns true when `password` matches this verifier.
    #[must_use]
    pub fn verify(&self, password: &str) -> bool {
        self.version == Self::VERSION && fingerprint(password.as_bytes()) == self.fingerprint
    }

    /// Returns true when `password` may become a new master password
    /// (length policy only; equality with `confirm` is the caller's job).
    #[must_use]
    pub fn is_acceptable_new_password(password: &str) -> bool {
        password.chars().count() >= Self::MIN_LEN
    }
}

/// Errors returned by secret stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    NotFound(SecretRef),
    Locked,
    InvalidMasterPassword,
    Backend(String),
}

impl fmt::Display for SecretError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(secret_ref) => write!(formatter, "secret not found: {secret_ref}"),
            Self::Locked => formatter.write_str("secret store is locked"),
            Self::InvalidMasterPassword => formatter.write_str("invalid master password"),
            Self::Backend(message) => write!(formatter, "secret backend error: {message}"),
        }
    }
}

impl Error for SecretError {}

impl From<io::Error> for SecretError {
    fn from(value: io::Error) -> Self {
        Self::Backend(format!("secret I/O error: {value}"))
    }
}

/// Boundary implemented by OS keychains and test doubles.
pub trait Keychain: Send + Sync {
    fn put(&self, secret_ref: SecretRef, secret: SecretString) -> Result<(), SecretError>;
    fn get(&self, secret_ref: &SecretRef) -> Result<SecretString, SecretError>;
    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError>;
}

/// In-memory encrypted store keyed by a master password.
#[derive(Debug)]
pub struct InMemoryEncryptedStore {
    master_fingerprint: u64,
    encrypted: Mutex<HashMap<SecretRef, Vec<u8>>>,
}

impl InMemoryEncryptedStore {
    #[must_use]
    pub fn new(master_password: impl AsRef<str>) -> Self {
        Self::from_encrypted(master_password, HashMap::new())
    }

    #[must_use]
    pub fn from_encrypted(
        master_password: impl AsRef<str>,
        encrypted: HashMap<SecretRef, Vec<u8>>,
    ) -> Self {
        Self {
            master_fingerprint: fingerprint(master_password.as_ref().as_bytes()),
            encrypted: Mutex::new(encrypted),
        }
    }

    pub fn put_with_master(
        &self,
        master_password: impl AsRef<str>,
        secret_ref: SecretRef,
        secret: impl Into<SecretString>,
    ) -> Result<(), SecretError> {
        self.ensure_master(master_password.as_ref())?;
        let ciphertext = xor_keystream(
            secret.into().expose_secret().as_bytes(),
            master_password.as_ref().as_bytes(),
            secret_ref.as_str().as_bytes(),
        );
        self.encrypted
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .insert(secret_ref, ciphertext);
        Ok(())
    }

    pub fn get_with_master(
        &self,
        master_password: impl AsRef<str>,
        secret_ref: &SecretRef,
    ) -> Result<SecretString, SecretError> {
        self.ensure_master(master_password.as_ref())?;
        let ciphertext = self
            .encrypted
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .get(secret_ref)
            .cloned()
            .ok_or_else(|| SecretError::NotFound(secret_ref.clone()))?;
        let plaintext = xor_keystream(
            &ciphertext,
            master_password.as_ref().as_bytes(),
            secret_ref.as_str().as_bytes(),
        );
        String::from_utf8(plaintext)
            .map(SecretString)
            .map_err(|_| SecretError::Backend("decrypted secret was not utf-8".to_owned()))
    }

    pub fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        self.encrypted
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .remove(secret_ref);
        Ok(())
    }

    #[must_use]
    pub fn encrypted_snapshot(&self, secret_ref: &SecretRef) -> Option<Vec<u8>> {
        self.encrypted.lock().ok()?.get(secret_ref).cloned()
    }

    #[must_use]
    pub fn encrypted_entries_snapshot(&self) -> HashMap<SecretRef, Vec<u8>> {
        self.encrypted
            .lock()
            .map(|entries| entries.clone())
            .unwrap_or_default()
    }

    fn ensure_master(&self, master_password: &str) -> Result<(), SecretError> {
        if fingerprint(master_password.as_bytes()) == self.master_fingerprint {
            Ok(())
        } else {
            Err(SecretError::InvalidMasterPassword)
        }
    }
}

/// Keychain fake backed by [`InMemoryEncryptedStore`].
#[derive(Debug)]
pub struct FakeKeychain {
    master_password: SecretString,
    store: InMemoryEncryptedStore,
}

impl FakeKeychain {
    #[must_use]
    pub fn new(master_password: impl Into<SecretString>) -> Self {
        let master_password = master_password.into();
        Self {
            store: InMemoryEncryptedStore::new(master_password.expose_secret()),
            master_password,
        }
    }

    #[must_use]
    pub const fn store(&self) -> &InMemoryEncryptedStore {
        &self.store
    }
}

impl Keychain for FakeKeychain {
    fn put(&self, secret_ref: SecretRef, secret: SecretString) -> Result<(), SecretError> {
        self.store
            .put_with_master(self.master_password.expose_secret(), secret_ref, secret)
    }

    fn get(&self, secret_ref: &SecretRef) -> Result<SecretString, SecretError> {
        self.store
            .get_with_master(self.master_password.expose_secret(), secret_ref)
    }

    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        self.store.delete(secret_ref)
    }
}

/// Maximum UTF-16 code units stored in a single chunk entry.
///
/// Windows Credential Manager caps a generic credential's blob at
/// `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 **bytes**). `keyring`'s Windows
/// backend encodes passwords as UTF-16 and rejects anything over
/// `utf16_units * 2 > 2560`, so the real ceiling is 1280 UTF-16 code units
/// (its `TooLong` message misleadingly renders the byte limit as "2560
/// chars"). 1000 code units keeps headroom for both ASCII and non-BMP text.
const OS_KEYCHAIN_CHUNK_UTF16_LIMIT: usize = 1000;

/// Versioned prefix of the small manifest stored in the base entry of a
/// chunked secret. The manifest carries only chunk count, lengths, and an
/// integrity digest — never plaintext.
const OS_KEYCHAIN_MANIFEST_PREFIX: &str = "yshell-secret-chunked:v1:";

/// Upper bound on the chunk count accepted from a manifest (~1 MiB of UTF-16
/// text at 1000 units per chunk).
const OS_KEYCHAIN_MAX_CHUNKS: usize = 1024;

/// Metadata kept in the base keychain entry for a value split across
/// `<ref>#chunk-0`, `<ref>#chunk-1`, ... entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChunkManifest {
    count: usize,
    total_utf16: usize,
    total_bytes: usize,
    digest: u64,
}

impl ChunkManifest {
    fn for_value(value: &str, count: usize) -> Self {
        Self {
            count,
            total_utf16: value.encode_utf16().count(),
            total_bytes: value.len(),
            digest: fingerprint(value.as_bytes()),
        }
    }

    fn encode(self) -> String {
        format!(
            "{OS_KEYCHAIN_MANIFEST_PREFIX}{}:{}:{}:{:016x}",
            self.count, self.total_utf16, self.total_bytes, self.digest
        )
    }
}

fn chunk_entry_name(secret_ref: &SecretRef, index: usize) -> String {
    format!("{}#chunk-{index}", secret_ref.as_str())
}

fn corrupt_chunked_secret_error(secret_ref: &SecretRef, detail: &str) -> SecretError {
    SecretError::Backend(format!(
        "corrupt chunked secret `{}`: {detail}",
        secret_ref.as_str()
    ))
}

/// Parses a base-entry value. `Ok(None)` means the value is a legacy/plain
/// secret stored directly in the base entry; `Err` means it claims to be a
/// chunk manifest but is malformed.
fn parse_chunk_manifest(
    secret_ref: &SecretRef,
    value: &str,
) -> Result<Option<ChunkManifest>, SecretError> {
    let Some(payload) = value.strip_prefix(OS_KEYCHAIN_MANIFEST_PREFIX) else {
        return Ok(None);
    };
    let mut parts = payload.split(':');
    let (Some(count), Some(total_utf16), Some(total_bytes), Some(digest), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Err(corrupt_chunked_secret_error(
            secret_ref,
            "malformed manifest",
        ));
    };
    let parse_field = |field: &str| -> Result<usize, SecretError> {
        field
            .parse::<usize>()
            .map_err(|_| corrupt_chunked_secret_error(secret_ref, "malformed manifest field"))
    };
    let count = parse_field(count)?;
    let total_utf16 = parse_field(total_utf16)?;
    let total_bytes = parse_field(total_bytes)?;
    if count == 0 || count > OS_KEYCHAIN_MAX_CHUNKS {
        return Err(corrupt_chunked_secret_error(
            secret_ref,
            "chunk count out of range",
        ));
    }
    // A UTF-8 string has at most 3 bytes per UTF-16 code unit (ASCII=1,
    // BMP=3, non-BMP=2), so anything larger is internally inconsistent.
    if total_utf16 > count.saturating_mul(OS_KEYCHAIN_CHUNK_UTF16_LIMIT)
        || total_bytes > total_utf16.saturating_mul(3)
    {
        return Err(corrupt_chunked_secret_error(
            secret_ref,
            "manifest totals inconsistent",
        ));
    }
    if digest.len() != 16 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(corrupt_chunked_secret_error(
            secret_ref,
            "malformed manifest digest",
        ));
    }
    let digest = u64::from_str_radix(digest, 16)
        .map_err(|_| corrupt_chunked_secret_error(secret_ref, "malformed manifest digest"))?;
    Ok(Some(ChunkManifest {
        count,
        total_utf16,
        total_bytes,
        digest,
    }))
}

/// Splits `value` on character boundaries so every chunk stays within
/// [`OS_KEYCHAIN_CHUNK_UTF16_LIMIT`] UTF-16 code units and remains valid UTF-8.
fn split_secret_into_chunks(
    secret_ref: &SecretRef,
    value: &str,
) -> Result<Vec<String>, SecretError> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_utf16 = 0usize;
    for character in value.chars() {
        let units = character.len_utf16();
        if current_utf16 + units > OS_KEYCHAIN_CHUNK_UTF16_LIMIT {
            chunks.push(std::mem::take(&mut current));
            current_utf16 = 0;
        }
        current.push(character);
        current_utf16 += units;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    if chunks.is_empty() || chunks.len() > OS_KEYCHAIN_MAX_CHUNKS {
        return Err(SecretError::Backend(format!(
            "secret `{}` is too large to store in the OS keychain",
            secret_ref.as_str()
        )));
    }
    Ok(chunks)
}

pub struct OsKeychain {
    service_name: String,
    /// Entries are cached by full credential name (base ref or chunk ref).
    /// Besides avoiding repeated construction, `keyring`'s in-memory mock
    /// credential keeps its data inside the `Entry`, so reusing the cached
    /// entry is what lets mock-backed tests observe a persistent store.
    entries: Mutex<HashMap<String, Entry>>,
}

impl OsKeychain {
    #[must_use]
    pub fn new(service_name: impl Into<String>) -> Self {
        Self {
            service_name: service_name.into(),
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn with_named_entry<T>(
        &self,
        name: &str,
        op: impl FnOnce(&Entry) -> Result<T, SecretError>,
    ) -> Result<T, SecretError> {
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| SecretError::Backend("os keychain mutex poisoned".to_owned()))?;
        if !entries.contains_key(name) {
            let entry = Entry::new(&self.service_name, name)
                .map_err(|error| map_keyring_error("build entry", error))?;
            entries.insert(name.to_owned(), entry);
        }
        let entry = entries
            .get(name)
            .ok_or_else(|| SecretError::Backend("os keychain entry cache miss".to_owned()))?;
        op(entry)
    }

    fn forget_named_entry(&self, name: &str) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.remove(name);
        }
    }

    fn read_named_entry(&self, name: &str, action: &str) -> Result<String, SecretError> {
        self.with_named_entry(name, |entry| {
            entry
                .get_password()
                .map_err(|error| map_keyring_error(action, error))
        })
    }

    fn delete_named_entry(&self, name: &str, action: &str) -> Result<(), SecretError> {
        let result = self.with_named_entry(name, |entry| {
            entry
                .delete_credential()
                .map_err(|error| map_keyring_error(action, error))
        });
        if result.is_ok() || matches!(result, Err(SecretError::NotFound(_))) {
            self.forget_named_entry(name);
        }
        result
    }

    /// Deletes the chunk entries in `indices`, treating already-missing chunks
    /// as removed. Other backend errors are surfaced so callers can retry.
    fn delete_chunk_entries(
        &self,
        secret_ref: &SecretRef,
        indices: std::ops::Range<usize>,
        action: &str,
    ) -> Result<(), SecretError> {
        for index in indices {
            let name = chunk_entry_name(secret_ref, index);
            match self.delete_named_entry(&name, action) {
                Ok(()) | Err(SecretError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl fmt::Debug for OsKeychain {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OsKeychain")
            .field("service_name", &self.service_name)
            .finish_non_exhaustive()
    }
}

impl Keychain for OsKeychain {
    fn put(&self, secret_ref: SecretRef, secret: SecretString) -> Result<(), SecretError> {
        let value = secret.expose_secret();
        // Inspect the previous base entry so chunks left over from a longer
        // chunked value can be removed once the new value is committed.
        let previous_count =
            match self.read_named_entry(secret_ref.as_str(), "inspect previous secret") {
                Ok(previous) => match parse_chunk_manifest(&secret_ref, &previous) {
                    Ok(Some(manifest)) => manifest.count,
                    // Legacy raw values carry no chunks. A corrupt manifest is
                    // treated like "unknown old chunks": overwriting repairs the
                    // base entry and any unidentifiable orphans are never read.
                    Ok(None) | Err(_) => 0,
                },
                Err(SecretError::NotFound(_)) => 0,
                Err(error) => return Err(error),
            };
        let utf16_len = value.encode_utf16().count();
        // Values within the limit keep the legacy single-entry layout so old
        // and new builds read them identically. A small value that happens to
        // start with the manifest prefix is escaped into a one-chunk manifest
        // so `get` cannot mistake it for metadata.
        let chunked = utf16_len > OS_KEYCHAIN_CHUNK_UTF16_LIMIT
            || value.starts_with(OS_KEYCHAIN_MANIFEST_PREFIX);
        let new_count = if chunked {
            let chunks = split_secret_into_chunks(&secret_ref, value)?;
            let new_count = chunks.len();
            // Store every chunk before publishing the manifest so the base
            // entry never points at chunks that have not been written yet.
            for (index, chunk) in chunks.iter().enumerate() {
                let name = chunk_entry_name(&secret_ref, index);
                self.with_named_entry(&name, |entry| {
                    entry
                        .set_password(chunk)
                        .map_err(|error| map_keyring_error("store secret chunk", error))
                })?;
            }
            let manifest = ChunkManifest::for_value(value, new_count);
            self.with_named_entry(secret_ref.as_str(), |entry| {
                entry
                    .set_password(&manifest.encode())
                    .map_err(|error| map_keyring_error("store secret manifest", error))
            })?;
            new_count
        } else {
            self.with_named_entry(secret_ref.as_str(), |entry| {
                entry
                    .set_password(value)
                    .map_err(|error| map_keyring_error("store secret", error))
            })?;
            0
        };
        if previous_count > new_count {
            self.delete_chunk_entries(
                &secret_ref,
                new_count..previous_count,
                "remove stale secret chunk",
            )?;
        }
        Ok(())
    }

    fn get(&self, secret_ref: &SecretRef) -> Result<SecretString, SecretError> {
        let raw = self.read_named_entry(secret_ref.as_str(), "load secret")?;
        let Some(manifest) = parse_chunk_manifest(secret_ref, &raw)? else {
            // Legacy small value stored directly in the base entry.
            return Ok(SecretString::from(raw));
        };
        let mut assembled = String::new();
        let mut assembled_utf16 = 0usize;
        for index in 0..manifest.count {
            let name = chunk_entry_name(secret_ref, index);
            let chunk = self
                .read_named_entry(&name, "load secret chunk")
                .map_err(|error| match error {
                    SecretError::NotFound(_) => SecretError::Backend(format!(
                        "chunked secret `{}` is missing chunk {index} of {}",
                        secret_ref.as_str(),
                        manifest.count
                    )),
                    other => other,
                })?;
            let chunk_utf16 = chunk.encode_utf16().count();
            if chunk.is_empty() || chunk_utf16 > OS_KEYCHAIN_CHUNK_UTF16_LIMIT {
                return Err(corrupt_chunked_secret_error(
                    secret_ref,
                    &format!("chunk {index} has invalid length"),
                ));
            }
            if chunk_utf16 > manifest.total_utf16.saturating_sub(assembled_utf16) {
                return Err(corrupt_chunked_secret_error(
                    secret_ref,
                    "chunk sizes exceed manifest total",
                ));
            }
            assembled.push_str(&chunk);
            assembled_utf16 += chunk_utf16;
        }
        if assembled_utf16 != manifest.total_utf16
            || assembled.len() != manifest.total_bytes
            || fingerprint(assembled.as_bytes()) != manifest.digest
        {
            return Err(corrupt_chunked_secret_error(
                secret_ref,
                "reassembled value does not match manifest",
            ));
        }
        Ok(SecretString::from(assembled))
    }

    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        let raw = match self.read_named_entry(secret_ref.as_str(), "load secret") {
            Ok(raw) => raw,
            // Preserve the pre-chunking error shape for a missing base entry.
            Err(SecretError::NotFound(_)) => {
                return Err(map_keyring_error("delete secret", keyring::Error::NoEntry));
            }
            Err(error) => return Err(error),
        };
        if let Ok(Some(manifest)) = parse_chunk_manifest(secret_ref, &raw) {
            // Remove chunks first: if this fails midway the base manifest
            // remains, so a retry still knows what to delete and `get` never
            // returns a partially reassembled value.
            self.delete_chunk_entries(secret_ref, 0..manifest.count, "delete secret chunk")?;
        }
        // Legacy raw values, and a corrupt manifest whose chunk count cannot
        // be trusted, only have a base entry to remove.
        self.delete_named_entry(secret_ref.as_str(), "delete secret")
    }
}

#[cfg(test)]
impl OsKeychain {
    /// Test-only: read the raw value of any credential name (base or chunk)
    /// through the same cached entry the production code uses, so the
    /// in-memory mock keyring behaves like a persistent store.
    fn test_raw_get(&self, name: &str) -> Option<String> {
        match self.read_named_entry(name, "test raw load") {
            Ok(value) => Some(value),
            Err(SecretError::NotFound(_)) => None,
            Err(error) => panic!("test raw load failed: {error}"),
        }
    }

    /// Test-only: write a raw value (simulates legacy data or tampering).
    fn test_raw_set(&self, name: &str, value: &str) {
        self.with_named_entry(name, |entry| {
            entry
                .set_password(value)
                .map_err(|error| map_keyring_error("test raw store", error))
        })
        .expect("test raw store");
    }

    /// Test-only: delete a raw credential entry (simulates a missing chunk).
    fn test_raw_delete(&self, name: &str) {
        let _ = self.delete_named_entry(name, "test raw delete");
    }
}

#[derive(Debug)]
pub struct FileKeychain {
    path: PathBuf,
    master_password: SecretString,
    store: Mutex<InMemoryEncryptedStore>,
}

impl FileKeychain {
    pub fn open_or_create(
        path: impl Into<PathBuf>,
        master_password: impl Into<SecretString>,
    ) -> Result<Self, SecretError> {
        let path = path.into();
        let master_password = master_password.into();
        let document = load_secret_document(&path)?;
        let encrypted = document
            .entries
            .into_iter()
            .map(|entry| (SecretRef::new(entry.secret_ref), entry.ciphertext))
            .collect();
        Ok(Self {
            path,
            store: Mutex::new(InMemoryEncryptedStore::from_encrypted(
                master_password.expose_secret(),
                encrypted,
            )),
            master_password,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn persist(&self) -> Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let entries = self
            .store
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .encrypted_entries_snapshot()
            .into_iter()
            .map(|(secret_ref, ciphertext)| SecretDocumentEntry {
                secret_ref: secret_ref.as_str().to_owned(),
                ciphertext,
            })
            .collect();
        let document = SecretDocument { entries };
        let serialized = toml::to_string_pretty(&document)
            .map_err(|error| SecretError::Backend(format!("serialize secret store: {error}")))?;
        fs::write(&self.path, serialized)?;
        Ok(())
    }
}

impl Keychain for FileKeychain {
    fn put(&self, secret_ref: SecretRef, secret: SecretString) -> Result<(), SecretError> {
        self.store
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .put_with_master(self.master_password.expose_secret(), secret_ref, secret)?;
        self.persist()
    }

    fn get(&self, secret_ref: &SecretRef) -> Result<SecretString, SecretError> {
        self.store
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .get_with_master(self.master_password.expose_secret(), secret_ref)
    }

    fn delete(&self, secret_ref: &SecretRef) -> Result<(), SecretError> {
        self.store
            .lock()
            .map_err(|_| SecretError::Backend("secret mutex poisoned".to_owned()))?
            .delete(secret_ref)?;
        self.persist()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
struct SecretDocument {
    #[serde(default)]
    entries: Vec<SecretDocumentEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SecretDocumentEntry {
    secret_ref: String,
    #[serde(default)]
    ciphertext: Vec<u8>,
}

fn load_secret_document(path: &Path) -> Result<SecretDocument, SecretError> {
    if !path.exists() {
        return Ok(SecretDocument::default());
    }
    let input = fs::read_to_string(path)?;
    toml::from_str(&input)
        .map_err(|error| SecretError::Backend(format!("parse secret store: {error}")))
}

fn map_keyring_error(action: &str, error: keyring::Error) -> SecretError {
    match error {
        keyring::Error::NoEntry => {
            SecretError::NotFound(SecretRef::new(format!("keyring://{action}")))
        }
        other => SecretError::Backend(format!("{action}: {other}")),
    }
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn xor_keystream(input: &[u8], master: &[u8], context: &[u8]) -> Vec<u8> {
    let seed = fingerprint(master) ^ fingerprint(context).rotate_left(17);
    input
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            let stream = seed
                .rotate_left((index % 63) as u32)
                .wrapping_add((index as u64).wrapping_mul(0x9e3779b97f4a7c15));
            byte ^ stream.to_le_bytes()[index % 8]
        })
        .collect()
}

/// Prefix identifying a secret value encrypted by [`encrypt_secret_envelope`].
pub const ENCRYPTED_ENVELOPE_PREFIX: &str = "gterm-enc:v1:";

const ENVELOPE_PBKDF2_ITERATIONS: u32 = 100_000;
const ENVELOPE_SALT_LEN: usize = 16;
const ENVELOPE_NONCE_LEN: usize = 12;

/// Returns `true` when `value` is an encrypted secret envelope produced by
/// [`encrypt_secret_envelope`].
#[must_use]
pub fn is_encrypted_envelope(value: &str) -> bool {
    value.starts_with(ENCRYPTED_ENVELOPE_PREFIX)
}

/// Generates a 256-bit cryptographically random password encoded as URL-safe
/// base64 (used as the config-stored fallback key when no master password is set).
pub fn generate_random_secret_password() -> Result<String, SecretError> {
    use base64::Engine as _;

    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| SecretError::Backend(format!("os csprng failed: {error}")))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// Encrypts `plaintext` using AES-256-GCM with a key derived via
/// PBKDF2-HMAC-SHA256 from `password`, random salt, and `context` as AAD.
pub fn encrypt_secret_envelope(
    password: &str,
    context: &str,
    plaintext: &str,
) -> Result<String, SecretError> {
    use aes_gcm::{
        aead::{Aead, KeyInit, Payload},
        Aes256Gcm, Nonce,
    };
    use base64::Engine as _;

    let mut salt = [0u8; ENVELOPE_SALT_LEN];
    let mut nonce_bytes = [0u8; ENVELOPE_NONCE_LEN];
    getrandom::getrandom(&mut salt)
        .map_err(|error| SecretError::Backend(format!("os csprng failed: {error}")))?;
    getrandom::getrandom(&mut nonce_bytes)
        .map_err(|error| SecretError::Backend(format!("os csprng failed: {error}")))?;

    let key = derive_envelope_key(password, &salt, context);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|error| SecretError::Backend(format!("init cipher: {error}")))?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext.as_bytes(),
                aad: context.as_bytes(),
            },
        )
        .map_err(|error| SecretError::Backend(format!("encrypt secret: {error}")))?;

    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(format!(
        "{ENCRYPTED_ENVELOPE_PREFIX}{}:{}:{}",
        b64.encode(salt),
        b64.encode(nonce_bytes),
        b64.encode(ciphertext)
    ))
}

/// Decrypts an envelope produced by [`encrypt_secret_envelope`].
pub fn decrypt_secret_envelope(
    password: &str,
    context: &str,
    encoded: &str,
) -> Result<String, SecretError> {
    use aes_gcm::{
        aead::{Aead, KeyInit, Payload},
        Aes256Gcm, Nonce,
    };
    use base64::Engine as _;

    let rest = encoded
        .strip_prefix(ENCRYPTED_ENVELOPE_PREFIX)
        .ok_or_else(|| {
            SecretError::Backend("invalid encrypted secret envelope prefix".to_owned())
        })?;
    let mut parts = rest.splitn(3, ':');
    let (Some(salt_b64), Some(nonce_b64), Some(ct_b64)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return Err(SecretError::Backend(
            "malformed encrypted secret envelope".to_owned(),
        ));
    };

    let b64 = base64::engine::general_purpose::STANDARD;
    let salt = b64
        .decode(salt_b64)
        .map_err(|error| SecretError::Backend(format!("decode salt: {error}")))?;
    let nonce_bytes = b64
        .decode(nonce_b64)
        .map_err(|error| SecretError::Backend(format!("decode nonce: {error}")))?;
    let ciphertext = b64
        .decode(ct_b64)
        .map_err(|error| SecretError::Backend(format!("decode ciphertext: {error}")))?;
    if salt.len() != ENVELOPE_SALT_LEN || nonce_bytes.len() != ENVELOPE_NONCE_LEN {
        return Err(SecretError::Backend(
            "invalid encrypted secret envelope dimensions".to_owned(),
        ));
    }

    let key = derive_envelope_key(password, &salt, context);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|error| SecretError::Backend(format!("init cipher: {error}")))?;
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: ciphertext.as_slice(),
                aad: context.as_bytes(),
            },
        )
        .map_err(|_| SecretError::InvalidMasterPassword)?;
    String::from_utf8(plaintext).map_err(|error| {
        SecretError::Backend(format!("decoded secret is not valid utf-8: {error}"))
    })
}

fn derive_envelope_key(password: &str, salt: &[u8], context: &str) -> [u8; 32] {
    let mut salted_context = Vec::with_capacity(salt.len() + 1 + context.len());
    salted_context.extend_from_slice(salt);
    salted_context.push(0);
    salted_context.extend_from_slice(context.as_bytes());
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(
        password.as_bytes(),
        &salted_context,
        ENVELOPE_PBKDF2_ITERATIONS,
        &mut key,
    );
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex as StdMutex, OnceLock};

    fn keyring_test_lock() -> &'static StdMutex<()> {
        static LOCK: OnceLock<StdMutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| StdMutex::new(()))
    }

    /// Installs the in-memory keyring mock. Callers must hold
    /// `keyring_test_lock()` so the process-global builder is not swapped
    /// while another test is creating entries.
    fn install_mock_keyring() {
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
    }

    fn patterned_secret(len: usize, seed: usize) -> String {
        (0..len)
            .map(|index| char::from(b'a' + ((index + seed * 7) % 26) as u8))
            .collect()
    }

    #[test]
    fn secret_ref_is_opaque_identifier() {
        let secret_ref = SecretRef::new("keychain://yshell/session/demo");
        assert_eq!(secret_ref.as_str(), "keychain://yshell/session/demo");
        assert_eq!(secret_ref.to_string(), "keychain://yshell/session/demo");
    }

    #[test]
    fn secret_string_does_not_leak_display_or_debug() {
        let secret = SecretString::from("correct horse battery staple");

        assert_eq!(secret.to_string(), "[REDACTED]");
        assert!(!format!("{secret:?}").contains("correct horse"));
    }

    #[test]
    fn encrypted_store_round_trips_without_plaintext_snapshot() {
        let store = InMemoryEncryptedStore::new("master");
        let secret_ref = SecretRef::new("mem://demo");

        store
            .put_with_master("master", secret_ref.clone(), "hunter2")
            .expect("secret stored");

        let snapshot = store.encrypted_snapshot(&secret_ref).expect("ciphertext");
        assert_ne!(snapshot, b"hunter2");
        assert_eq!(
            store
                .get_with_master("master", &secret_ref)
                .expect("secret loaded")
                .expose_secret(),
            "hunter2"
        );
        assert_eq!(
            store.get_with_master("wrong", &secret_ref).unwrap_err(),
            SecretError::InvalidMasterPassword
        );
    }

    #[test]
    fn fake_keychain_implements_boundary() {
        let keychain = FakeKeychain::new("master");
        let secret_ref = SecretRef::new("fake://session/password");

        keychain
            .put(secret_ref.clone(), SecretString::from("top-secret"))
            .expect("put");

        assert_eq!(
            keychain.get(&secret_ref).expect("get").expose_secret(),
            "top-secret"
        );
        keychain.delete(&secret_ref).expect("delete");
        assert!(matches!(
            keychain.get(&secret_ref),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn file_keychain_persists_ciphertext_without_plaintext() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("secret-store.toml");
        let keychain = FileKeychain::open_or_create(&path, "master").expect("keychain");
        let secret_ref = SecretRef::new("file://session/password");

        keychain
            .put(secret_ref.clone(), SecretString::from("top-secret"))
            .expect("put");

        let on_disk = fs::read_to_string(&path).expect("read store");
        assert!(on_disk.contains(secret_ref.as_str()));
        assert!(!on_disk.contains("top-secret"));

        let reopened = FileKeychain::open_or_create(&path, "master").expect("reopen");
        assert_eq!(
            reopened.get(&secret_ref).expect("get").expose_secret(),
            "top-secret"
        );
    }

    #[test]
    fn master_password_verifier_accepts_only_the_original_password() {
        let verifier = MasterPasswordVerifier::from_password("correct horse");
        assert!(verifier.verify("correct horse"));
        assert!(!verifier.verify("correct horse "));
        assert!(!verifier.verify(""));
        assert!(!verifier.verify("Correct horse"));
    }

    #[test]
    fn master_password_verifier_never_leaks_the_password() {
        let verifier = MasterPasswordVerifier::from_password("hunter2-secret");
        let debug = format!("{verifier:?}");
        assert!(!debug.contains("hunter2"));
        assert!(debug.contains("fingerprint"));
    }

    #[test]
    fn master_password_verifier_round_trips_through_serde() {
        let verifier = MasterPasswordVerifier::from_password("seventeen-chars!");
        let encoded = toml::to_string(&verifier).expect("serialize verifier");
        assert!(!encoded.contains("seventeen"));
        let decoded: MasterPasswordVerifier = toml::from_str(&encoded).expect("deserialize");
        assert_eq!(decoded, verifier);
        assert!(decoded.verify("seventeen-chars!"));
    }

    #[test]
    fn master_password_minimum_length_policy() {
        assert!(!MasterPasswordVerifier::is_acceptable_new_password(
            "1234567"
        ));
        assert!(MasterPasswordVerifier::is_acceptable_new_password(
            "12345678"
        ));
        // Counted in characters, not bytes (CJK passwords are valid).
        assert!(MasterPasswordVerifier::is_acceptable_new_password(
            "密码密码密码密码"
        ));
    }

    #[test]
    fn os_keychain_implements_real_keyring_boundary_via_mock_store() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();

        let keychain = OsKeychain::new("yshell-test");
        let secret_ref = SecretRef::new("keychain://yshell/session/demo");
        keychain
            .put(secret_ref.clone(), SecretString::from("platform-secret"))
            .expect("put");

        assert_eq!(
            keychain.get(&secret_ref).expect("get").expose_secret(),
            "platform-secret"
        );
        keychain.delete(&secret_ref).expect("delete");
        assert!(matches!(
            keychain.get(&secret_ref),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn os_keychain_small_and_boundary_values_keep_the_legacy_single_entry_layout() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();
        let keychain = OsKeychain::new("yshell-test-boundary");
        let secret_ref = SecretRef::new("keychain://yshell/session/boundary");

        // A value written by an older build (plain base entry, no manifest) is
        // read back unchanged.
        keychain.test_raw_set(secret_ref.as_str(), "legacy-small-secret");
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("legacy get")
                .expose_secret(),
            "legacy-small-secret"
        );

        let at_limit = "a".repeat(OS_KEYCHAIN_CHUNK_UTF16_LIMIT);
        for value in ["", "platform-secret", at_limit.as_str()] {
            keychain
                .put(secret_ref.clone(), SecretString::from(value))
                .expect("put");
            assert_eq!(
                keychain.test_raw_get(secret_ref.as_str()).as_deref(),
                Some(value),
                "values up to the UTF-16 limit must keep the legacy raw layout"
            );
            assert_eq!(
                keychain.test_raw_get(&chunk_entry_name(&secret_ref, 0)),
                None,
                "raw values must not create chunk entries"
            );
            assert_eq!(
                keychain.get(&secret_ref).expect("get").expose_secret(),
                value
            );
        }

        // Non-BMP characters count as two UTF-16 code units: 500 key emoji
        // equal the 1000-unit limit and still stay in the base entry...
        let exactly_limit = "🔑".repeat(OS_KEYCHAIN_CHUNK_UTF16_LIMIT / 2);
        assert_eq!(
            exactly_limit.encode_utf16().count(),
            OS_KEYCHAIN_CHUNK_UTF16_LIMIT
        );
        keychain
            .put(
                secret_ref.clone(),
                SecretString::from(exactly_limit.as_str()),
            )
            .expect("put emoji at limit");
        assert_eq!(
            keychain.test_raw_get(secret_ref.as_str()).as_deref(),
            Some(exactly_limit.as_str())
        );
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get emoji at limit")
                .expose_secret(),
            exactly_limit
        );

        // ...adding one more code unit splits into chunks on a character
        // boundary, never in the middle of a surrogate pair.
        let over_limit = format!("{exactly_limit}!");
        assert_eq!(
            over_limit.encode_utf16().count(),
            OS_KEYCHAIN_CHUNK_UTF16_LIMIT + 1
        );
        keychain
            .put(secret_ref.clone(), SecretString::from(over_limit.as_str()))
            .expect("put emoji over limit");
        let raw_base = keychain
            .test_raw_get(secret_ref.as_str())
            .expect("manifest");
        assert!(raw_base.starts_with(OS_KEYCHAIN_MANIFEST_PREFIX));
        assert!(raw_base.encode_utf16().count() <= OS_KEYCHAIN_CHUNK_UTF16_LIMIT);
        assert_eq!(
            keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, 0))
                .as_deref(),
            Some(exactly_limit.as_str())
        );
        assert_eq!(
            keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, 1))
                .as_deref(),
            Some("!")
        );
        assert_eq!(
            keychain.test_raw_get(&chunk_entry_name(&secret_ref, 2)),
            None
        );
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get emoji over limit")
                .expose_secret(),
            over_limit
        );
    }

    #[test]
    fn os_keychain_round_trips_a_large_secret_across_chunk_entries() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();
        let keychain = OsKeychain::new("yshell-test-large");
        let secret_ref = SecretRef::new("keychain://yshell/keys/rsa4096-material");
        let value = patterned_secret(7000, 0);

        keychain
            .put(secret_ref.clone(), SecretString::from(value.as_str()))
            .expect("put large");

        let raw_base = keychain
            .test_raw_get(secret_ref.as_str())
            .expect("manifest base");
        assert!(raw_base.starts_with(OS_KEYCHAIN_MANIFEST_PREFIX));
        assert!(
            raw_base.encode_utf16().count() <= OS_KEYCHAIN_CHUNK_UTF16_LIMIT,
            "the base entry must only hold the small manifest"
        );
        assert!(
            raw_base.encode_utf16().count() < 1280,
            "the manifest must fit Windows Credential Manager's 2560-byte blob"
        );
        assert!(!raw_base.contains(&value[..64]));

        let mut reassembled = String::new();
        let mut chunk_count = 0usize;
        while let Some(chunk) = keychain.test_raw_get(&chunk_entry_name(&secret_ref, chunk_count)) {
            assert!(!chunk.is_empty());
            assert!(
                chunk.encode_utf16().count() <= OS_KEYCHAIN_CHUNK_UTF16_LIMIT,
                "chunk {chunk_count} must stay under the platform limit"
            );
            reassembled.push_str(&chunk);
            chunk_count += 1;
        }
        let expected_chunks = value.len().div_ceil(OS_KEYCHAIN_CHUNK_UTF16_LIMIT);
        assert_eq!(chunk_count, expected_chunks);
        assert_eq!(chunk_count, 7);
        assert_eq!(reassembled, value);
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get large")
                .expose_secret(),
            value
        );

        // Delete removes the base entry and every chunk.
        keychain.delete(&secret_ref).expect("delete large");
        assert_eq!(keychain.test_raw_get(secret_ref.as_str()), None);
        for index in 0..chunk_count {
            assert_eq!(
                keychain.test_raw_get(&chunk_entry_name(&secret_ref, index)),
                None,
                "chunk {index} left behind after delete"
            );
        }
        assert!(matches!(
            keychain.get(&secret_ref),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn os_keychain_overwrite_cleans_up_chunks_when_the_length_changes() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();
        let keychain = OsKeychain::new("yshell-test-overwrite");
        let secret_ref = SecretRef::new("keychain://yshell/keys/overwrite");
        let short = "short-secret";
        let four_chunks = patterned_secret(3600, 1);
        let six_chunks = patterned_secret(5600, 2);
        let three_chunks = patterned_secret(2600, 3);

        // Legacy raw -> large.
        keychain
            .put(secret_ref.clone(), SecretString::from(short))
            .expect("put short");
        assert_eq!(
            keychain.test_raw_get(secret_ref.as_str()).as_deref(),
            Some(short)
        );
        keychain
            .put(secret_ref.clone(), SecretString::from(four_chunks.as_str()))
            .expect("small -> four chunks");
        assert_eq!(
            keychain.get(&secret_ref).expect("get four").expose_secret(),
            four_chunks
        );
        for index in 0..4 {
            assert!(keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, index))
                .is_some());
        }
        assert_eq!(
            keychain.test_raw_get(&chunk_entry_name(&secret_ref, 4)),
            None
        );

        // Growing chunked -> chunked.
        keychain
            .put(secret_ref.clone(), SecretString::from(six_chunks.as_str()))
            .expect("four -> six chunks");
        assert_eq!(
            keychain.get(&secret_ref).expect("get six").expose_secret(),
            six_chunks
        );
        for index in 0..6 {
            assert!(keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, index))
                .is_some());
        }
        assert_eq!(
            keychain.test_raw_get(&chunk_entry_name(&secret_ref, 6)),
            None
        );

        // Shrinking chunked -> chunked removes the stale tail chunks.
        keychain
            .put(
                secret_ref.clone(),
                SecretString::from(three_chunks.as_str()),
            )
            .expect("six -> three chunks");
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get three")
                .expose_secret(),
            three_chunks
        );
        for index in 0..3 {
            assert!(keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, index))
                .is_some());
        }
        for index in 3..6 {
            assert_eq!(
                keychain.test_raw_get(&chunk_entry_name(&secret_ref, index)),
                None,
                "stale chunk {index} survived shrink overwrite"
            );
        }

        // Chunked -> small goes back to the legacy raw layout and drops all chunks.
        keychain
            .put(secret_ref.clone(), SecretString::from("tiny-again"))
            .expect("three -> raw");
        assert_eq!(
            keychain.test_raw_get(secret_ref.as_str()).as_deref(),
            Some("tiny-again")
        );
        assert_eq!(
            keychain.get(&secret_ref).expect("get tiny").expose_secret(),
            "tiny-again"
        );
        for index in 0..6 {
            assert_eq!(
                keychain.test_raw_get(&chunk_entry_name(&secret_ref, index)),
                None,
                "chunk {index} survived overwrite to a small value"
            );
        }

        // Small -> large again, then delete and reuse the same ref.
        keychain
            .put(secret_ref.clone(), SecretString::from(six_chunks.as_str()))
            .expect("raw -> six chunks");
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get six again")
                .expose_secret(),
            six_chunks
        );
        keychain.delete(&secret_ref).expect("delete");
        assert!(matches!(
            keychain.get(&secret_ref),
            Err(SecretError::NotFound(_))
        ));
        keychain
            .put(secret_ref.clone(), SecretString::from("reused-ref"))
            .expect("put after delete");
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get reused")
                .expose_secret(),
            "reused-ref"
        );
    }

    #[test]
    fn os_keychain_reports_missing_and_corrupt_chunks_without_leaking_plaintext() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();
        let keychain = OsKeychain::new("yshell-test-corrupt");
        let secret_ref = SecretRef::new("keychain://yshell/keys/corrupt");
        let value = format!("TOP-SECRET-MARKER-{}", patterned_secret(4300, 4));

        keychain
            .put(secret_ref.clone(), SecretString::from(value.as_str()))
            .expect("put large");
        let manifest = keychain
            .test_raw_get(secret_ref.as_str())
            .expect("manifest");
        assert!(
            !manifest.contains("TOP-SECRET-MARKER"),
            "manifest must not contain secret material"
        );

        // Missing chunk -> explicit error naming the missing index.
        let chunk1_name = chunk_entry_name(&secret_ref, 1);
        let saved_chunk1 = keychain.test_raw_get(&chunk1_name).expect("chunk 1");
        keychain.test_raw_delete(&chunk1_name);
        let error = keychain
            .get(&secret_ref)
            .expect_err("missing chunk must fail");
        assert!(
            matches!(&error, SecretError::Backend(message) if message.contains("missing chunk 1")),
            "unexpected error: {error}"
        );
        assert!(!error.to_string().contains("TOP-SECRET-MARKER"));
        keychain.test_raw_set(&chunk1_name, &saved_chunk1);
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("restored chunk 1")
                .expose_secret(),
            value
        );

        // Tampered chunk content with the same length fails the integrity check.
        let chunk0_name = chunk_entry_name(&secret_ref, 0);
        let saved_chunk0 = keychain.test_raw_get(&chunk0_name).expect("chunk 0");
        let mut tampered = saved_chunk0.clone().into_bytes();
        tampered[10] = if tampered[10] == b'z' { b'y' } else { b'z' };
        keychain.test_raw_set(&chunk0_name, &String::from_utf8(tampered).expect("utf8"));
        let error = keychain
            .get(&secret_ref)
            .expect_err("tampered chunk must fail");
        assert!(
            matches!(&error, SecretError::Backend(message) if message.contains("does not match manifest")),
            "unexpected error: {error}"
        );
        assert!(!error.to_string().contains("TOP-SECRET-MARKER"));

        // An oversized chunk entry is rejected explicitly.
        keychain.test_raw_set(&chunk0_name, &"x".repeat(OS_KEYCHAIN_CHUNK_UTF16_LIMIT + 1));
        let error = keychain
            .get(&secret_ref)
            .expect_err("oversized chunk must fail");
        assert!(
            matches!(&error, SecretError::Backend(message) if message.contains("invalid length")),
            "unexpected error: {error}"
        );
        keychain.test_raw_set(&chunk0_name, &saved_chunk0);
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("restored chunk 0")
                .expose_secret(),
            value
        );

        // Malformed manifests and out-of-range counts are explicit errors.
        for (bad_manifest, expected) in [
            (
                format!("{OS_KEYCHAIN_MANIFEST_PREFIX}not-a-manifest"),
                "malformed manifest",
            ),
            (
                format!("{OS_KEYCHAIN_MANIFEST_PREFIX}99999:1:1:0000000000000000"),
                "chunk count out of range",
            ),
            (
                ChunkManifest {
                    digest: 0,
                    ..ChunkManifest::for_value(&value, 5)
                }
                .encode(),
                "does not match manifest",
            ),
            (
                format!("{OS_KEYCHAIN_MANIFEST_PREFIX}1:1:1:zzzzzzzzzzzzzzzz"),
                "malformed manifest digest",
            ),
        ] {
            keychain.test_raw_set(secret_ref.as_str(), &bad_manifest);
            let error = keychain
                .get(&secret_ref)
                .expect_err("bad manifest must fail");
            assert!(
                matches!(&error, SecretError::Backend(message) if message.contains(expected)),
                "expected `{expected}` in error, got: {error}"
            );
            assert!(!error.to_string().contains("TOP-SECRET-MARKER"));
        }

        // A manifest claiming more chunks than exist reports the first missing one.
        keychain.test_raw_set(
            secret_ref.as_str(),
            &ChunkManifest::for_value(&value, 9).encode(),
        );
        let error = keychain
            .get(&secret_ref)
            .expect_err("missing tail chunk must fail");
        assert!(
            matches!(&error, SecretError::Backend(message) if message.contains("missing chunk")),
            "unexpected error: {error}"
        );

        // A corrupt base entry can still be overwritten with a fresh value.
        let replacement = patterned_secret(3200, 5);
        keychain
            .put(secret_ref.clone(), SecretString::from(replacement.as_str()))
            .expect("repair overwrite");
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("repaired get")
                .expose_secret(),
            replacement
        );
    }

    #[test]
    fn os_keychain_escapes_small_plaintext_that_starts_with_the_manifest_prefix() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();
        let keychain = OsKeychain::new("yshell-test-prefix");
        let secret_ref = SecretRef::new("keychain://yshell/keys/prefix-collision");

        // This is a short plaintext value that looks exactly like a manifest.
        let looks_like_manifest = format!("{OS_KEYCHAIN_MANIFEST_PREFIX}1:5:5:0000000000000000");
        keychain
            .put(
                secret_ref.clone(),
                SecretString::from(looks_like_manifest.as_str()),
            )
            .expect("put manifest-looking value");
        let raw_base = keychain
            .test_raw_get(secret_ref.as_str())
            .expect("escaped base");
        assert!(raw_base.starts_with(OS_KEYCHAIN_MANIFEST_PREFIX));
        assert_ne!(raw_base, looks_like_manifest);
        assert_eq!(
            keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, 0))
                .as_deref(),
            Some(looks_like_manifest.as_str())
        );
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get escaped")
                .expose_secret(),
            looks_like_manifest
        );

        let second = format!("{OS_KEYCHAIN_MANIFEST_PREFIX}this-is-also-plaintext");
        keychain
            .put(secret_ref.clone(), SecretString::from(second.as_str()))
            .expect("overwrite escaped");
        assert_eq!(
            keychain
                .test_raw_get(&chunk_entry_name(&secret_ref, 0))
                .as_deref(),
            Some(second.as_str())
        );
        assert_eq!(
            keychain.test_raw_get(&chunk_entry_name(&secret_ref, 1)),
            None
        );
        assert_eq!(
            keychain
                .get(&secret_ref)
                .expect("get escaped 2")
                .expose_secret(),
            second
        );

        keychain.delete(&secret_ref).expect("delete escaped");
        assert_eq!(keychain.test_raw_get(secret_ref.as_str()), None);
        assert_eq!(
            keychain.test_raw_get(&chunk_entry_name(&secret_ref, 0)),
            None
        );
        assert!(matches!(
            keychain.get(&secret_ref),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn os_keychain_delete_removes_remaining_chunks_when_one_is_already_missing() {
        let _guard = keyring_test_lock().lock().expect("test lock");
        install_mock_keyring();
        let keychain = OsKeychain::new("yshell-test-delete-missing");
        let secret_ref = SecretRef::new("keychain://yshell/keys/delete-missing");
        let value = patterned_secret(3600, 6);

        keychain
            .put(secret_ref.clone(), SecretString::from(value.as_str()))
            .expect("put");
        keychain.test_raw_delete(&chunk_entry_name(&secret_ref, 1));
        keychain
            .delete(&secret_ref)
            .expect("delete must tolerate an already-missing chunk");
        assert_eq!(keychain.test_raw_get(secret_ref.as_str()), None);
        for index in 0..4 {
            assert_eq!(
                keychain.test_raw_get(&chunk_entry_name(&secret_ref, index)),
                None,
                "chunk {index} left behind after delete"
            );
        }
        assert!(matches!(
            keychain.get(&secret_ref),
            Err(SecretError::NotFound(_))
        ));
    }
}
