//! Real Windows Credential Manager round-trip for long secrets (BUG-A1).
//!
//! Lives in its own integration-test binary so the in-memory keyring mock used
//! by `src/lib.rs` unit tests cannot replace the real Windows credential store
//! in this process. Every credential uses a unique service name and is removed
//! by a cleanup guard, even when an assertion fails.

#![cfg(target_os = "windows")]

use std::time::{SystemTime, UNIX_EPOCH};

use yshell_secret::{Keychain, OsKeychain, SecretError, SecretRef, SecretString};

/// Windows `CRED_MAX_CREDENTIAL_BLOB_SIZE` is 2560 bytes; `keyring` stores the
/// password as UTF-16 (2 bytes per code unit), so one entry can hold at most
/// 1280 UTF-16 code units.
const WINDOWS_UTF16_CREDENTIAL_LIMIT: usize = 1280;

fn unique_stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default()
}

/// Cleanup guard: tracks every credential name this test may create under its
/// unique service and deletes them (base and chunk entries) on drop.
struct RealCredentialCleanup {
    service: String,
    names: Vec<String>,
}

impl RealCredentialCleanup {
    fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
            names: Vec::new(),
        }
    }

    fn track_name(&mut self, name: &str) {
        if !self.names.iter().any(|known| known == name) {
            self.names.push(name.to_owned());
        }
    }

    /// Tracks the base entry plus a generous range of `#chunk-i` names so a
    /// failure in the middle of a chunked write cannot leak entries either.
    fn track_secret(&mut self, secret_ref: &SecretRef) {
        self.track_name(secret_ref.as_str());
        for index in 0..16 {
            self.track_name(&format!("{}#chunk-{index}", secret_ref.as_str()));
        }
    }
}

impl Drop for RealCredentialCleanup {
    fn drop(&mut self) {
        for name in &self.names {
            if let Ok(entry) = keyring::Entry::new(&self.service, name) {
                let _ = entry.delete_credential();
            }
        }
    }
}

fn raw_credential(service: &str, name: &str) -> Option<String> {
    match keyring::Entry::new(service, name)
        .expect("build real Windows credential entry")
        .get_password()
    {
        Ok(value) => Some(value),
        Err(keyring::Error::NoEntry) => None,
        Err(error) => panic!("read raw credential `{name}` failed: {error}"),
    }
}

/// Reads `<secret-ref>#chunk-0`, `#chunk-1`, ... directly from the real
/// Windows Credential Manager until the first missing entry.
fn raw_chunk_entries(service: &str, secret_ref: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    for index in 0..64 {
        let name = format!("{secret_ref}#chunk-{index}");
        match raw_credential(service, &name) {
            Some(chunk) => chunks.push(chunk),
            None => return chunks,
        }
    }
    panic!("runaway chunk count for `{secret_ref}`");
}

fn assert_chunks_are_within_windows_limit(chunks: &[String]) {
    for (index, chunk) in chunks.iter().enumerate() {
        assert!(!chunk.is_empty(), "chunk {index} must not be empty");
        let utf16_units = chunk.encode_utf16().count();
        assert!(
            utf16_units <= 1000,
            "chunk {index} is {utf16_units} UTF-16 units; the chunk writer must stay well under \
             the Windows Credential Manager limit of {WINDOWS_UTF16_CREDENTIAL_LIMIT} units"
        );
    }
}

fn assert_base_is_small_manifest(service: &str, secret_ref: &str, plaintext: &str) -> String {
    let raw_base =
        raw_credential(service, secret_ref).expect("chunked secret must have a base entry");
    assert_ne!(
        raw_base, plaintext,
        "large values must not live in the base entry"
    );
    let base_utf16 = raw_base.encode_utf16().count();
    assert!(
        base_utf16 < WINDOWS_UTF16_CREDENTIAL_LIMIT,
        "base entry is {base_utf16} UTF-16 units; the manifest must fit the real OS limit"
    );
    assert!(
        raw_base.starts_with("yshell-secret-chunked:v1:"),
        "base entry must be the versioned chunk manifest, got {raw_base:?}"
    );
    let plaintext_prefix: String = plaintext.chars().take(24).collect();
    assert!(
        !raw_base.contains(&plaintext_prefix),
        "manifest must never contain secret material"
    );
    raw_base
}

#[test]
fn real_windows_credential_manager_round_trips_long_secrets_and_cleans_up() {
    let stamp = unique_stamp();
    let pid = std::process::id();
    let service = format!("yshell-kc17-real-{pid}-{stamp}");
    let large_ref = SecretRef::new(format!("secret-kc17-long-{pid}-{stamp}"));
    let legacy_ref = SecretRef::new(format!("secret-kc17-legacy-{pid}-{stamp}"));

    let mut cleanup = RealCredentialCleanup::new(&service);
    cleanup.track_secret(&large_ref);
    cleanup.track_secret(&legacy_ref);
    let keychain = OsKeychain::new(&service);

    // 0) Backward compatibility: a plain small value written directly by the
    // pre-chunking layout is read back untouched by `OsKeychain::get`.
    keyring::Entry::new(&service, legacy_ref.as_str())
        .expect("legacy entry")
        .set_password("legacy-small-value")
        .expect("write raw legacy credential");
    assert_eq!(
        keychain
            .get(&legacy_ref)
            .expect("read legacy raw entry")
            .expose_secret(),
        "legacy-small-value"
    );

    // 1) Small values written by the new `OsKeychain` keep the legacy single
    // entry layout (no manifest, no chunk entries).
    keychain
        .put(large_ref.clone(), SecretString::from("tiny-plaintext"))
        .expect("store small value");
    assert_eq!(
        raw_credential(&service, large_ref.as_str()).as_deref(),
        Some("tiny-plaintext")
    );
    assert!(
        raw_chunk_entries(&service, large_ref.as_str()).is_empty(),
        "small values must not create chunk entries"
    );
    assert_eq!(
        keychain
            .get(&large_ref)
            .expect("read small value")
            .expose_secret(),
        "tiny-plaintext"
    );

    // 2) ~6.4 KB in the same shape/length range as an RSA-4096 OpenSSH key +
    // encrypted envelope: base entry = small manifest, value split into <=1000
    // UTF-16 unit chunks, each stored in the real Windows Credential Manager.
    let big_ascii: String = (0..6400)
        .map(|index| {
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[index % 64] as char
        })
        .collect();
    keychain
        .put(large_ref.clone(), SecretString::from(big_ascii.as_str()))
        .expect("store 6.4KB value in real Windows Credential Manager");
    let first_manifest = assert_base_is_small_manifest(&service, large_ref.as_str(), &big_ascii);
    let first_chunks = raw_chunk_entries(&service, large_ref.as_str());
    assert_eq!(
        first_chunks.len(),
        7,
        "6400 ASCII chars must split into 7 chunks"
    );
    assert_chunks_are_within_windows_limit(&first_chunks);
    assert_eq!(first_chunks.concat(), big_ascii);
    assert_eq!(
        keychain
            .get(&large_ref)
            .expect("read 6.4KB value")
            .expose_secret(),
        big_ascii
    );
    // A separate OsKeychain over the same service is what a freshly started
    // process does: it must reassemble the same value from the real OS store.
    let fresh = OsKeychain::new(&service);
    assert_eq!(
        fresh
            .get(&large_ref)
            .expect("fresh OsKeychain reads real chunks")
            .expose_secret(),
        big_ascii
    );

    // 3) Overwrite with a longer value: more chunks, new manifest, no stale tail.
    let longer_ascii: String = (0..8200)
        .map(|index| {
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[index % 64] as char
        })
        .collect();
    keychain
        .put(large_ref.clone(), SecretString::from(longer_ascii.as_str()))
        .expect("overwrite with 8.2KB value");
    let grown_manifest = assert_base_is_small_manifest(&service, large_ref.as_str(), &longer_ascii);
    assert_ne!(grown_manifest, first_manifest);
    let grown_chunks = raw_chunk_entries(&service, large_ref.as_str());
    assert_eq!(grown_chunks.len(), 9);
    assert_chunks_are_within_windows_limit(&grown_chunks);
    assert_eq!(grown_chunks.concat(), longer_ascii);
    assert_eq!(
        fresh
            .get(&large_ref)
            .expect("fresh read after grow")
            .expose_secret(),
        longer_ascii
    );

    // 4) Overwrite with a shorter, multi-byte UTF-16 value: shrinking removes
    // the old tail chunks and splits on character boundaries (each repetition
    // is 密=1 + 钥=1 + 🔑=2 surrogate units = 4 UTF-16 units / 10 UTF-8 bytes).
    let unicode_value = "密钥🔑".repeat(675);
    assert_eq!(unicode_value.encode_utf16().count(), 2700);
    keychain
        .put(
            large_ref.clone(),
            SecretString::from(unicode_value.as_str()),
        )
        .expect("overwrite with 2.7KB UTF-16 value");
    assert_base_is_small_manifest(&service, large_ref.as_str(), &unicode_value);
    let shrunk_chunks = raw_chunk_entries(&service, large_ref.as_str());
    assert_eq!(
        shrunk_chunks.len(),
        3,
        "2700 UTF-16 units must split into 3 chunks"
    );
    assert_chunks_are_within_windows_limit(&shrunk_chunks);
    assert_eq!(shrunk_chunks.concat(), unicode_value);
    assert_eq!(
        keychain
            .get(&large_ref)
            .expect("read unicode value")
            .expose_secret(),
        unicode_value
    );

    // 5) Overwrite large -> small: back to the legacy raw layout, every chunk gone.
    keychain
        .put(large_ref.clone(), SecretString::from("small-after-large"))
        .expect("overwrite large with small");
    assert_eq!(
        raw_credential(&service, large_ref.as_str()).as_deref(),
        Some("small-after-large")
    );
    assert!(
        raw_chunk_entries(&service, large_ref.as_str()).is_empty(),
        "overwriting a chunked value with a small one must remove every chunk"
    );
    assert_eq!(
        keychain
            .get(&large_ref)
            .expect("read small-after-large")
            .expose_secret(),
        "small-after-large"
    );

    // 6) Store a long value again, then delete: base + all chunks disappear.
    keychain
        .put(large_ref.clone(), SecretString::from(big_ascii.as_str()))
        .expect("store long value again");
    assert_eq!(raw_chunk_entries(&service, large_ref.as_str()).len(), 7);
    keychain.delete(&large_ref).expect("delete long value");
    assert_eq!(raw_credential(&service, large_ref.as_str()), None);
    assert!(
        raw_chunk_entries(&service, large_ref.as_str()).is_empty(),
        "delete must remove every chunk entry"
    );
    assert!(matches!(
        keychain.get(&large_ref),
        Err(SecretError::NotFound(_))
    ));
    assert!(matches!(
        OsKeychain::new(&service).get(&large_ref),
        Err(SecretError::NotFound(_))
    ));
    // Delete is repeatable: the second call reports NotFound and removes nothing else.
    assert!(matches!(
        keychain.delete(&large_ref),
        Err(SecretError::NotFound(_))
    ));

    // The legacy entry is untouched by all of the above; drop removes it.
    assert_eq!(
        raw_credential(&service, legacy_ref.as_str()).as_deref(),
        Some("legacy-small-value")
    );
}
