//! Opaque numeric identifiers for persisted and runtime entities.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generates an opaque identifier of the form `{prefix}-{8-digit-number}`.
#[must_use]
pub fn generate_opaque_id(prefix: &str) -> String {
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(seq);
    hasher.write_u128(nanos);
    hasher.write(prefix.as_bytes());
    let digits = 10_000_000 + (hasher.finish() % 90_000_000);
    format!("{prefix}-{digits}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn generates_prefix_plus_eight_digits() {
        for prefix in [
            "tab",
            "session",
            "saved-session",
            "folder",
            "proxy",
            "key",
            "auth",
            "secret",
        ] {
            let id = generate_opaque_id(prefix);
            let expected_prefix = format!("{prefix}-");
            let suffix = id
                .strip_prefix(&expected_prefix)
                .expect("id should start with prefix-");
            assert_eq!(suffix.len(), 8, "unexpected suffix length for {id}");
            assert!(
                suffix.bytes().all(|byte| byte.is_ascii_digit()),
                "non-digit suffix in {id}"
            );
            let value: u64 = suffix.parse().expect("numeric suffix");
            assert!((10_000_000..=99_999_999).contains(&value));
        }
    }

    #[test]
    fn generates_distinct_ids_in_rapid_calls() {
        let mut seen = BTreeSet::new();
        for _ in 0..256 {
            let id = generate_opaque_id("session");
            assert!(seen.insert(id), "collision detected in rapid calls");
        }
    }
}
