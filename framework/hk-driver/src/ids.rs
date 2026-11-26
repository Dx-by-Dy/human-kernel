//! Raw identifiers: random ones, ones derived from external IDs, and their stored form.

use sha2::{Digest, Sha256};

/// 128 random bits: a key, an ID or a UID nobody has (D58, item 6). Panics only if the
/// operating system has no source of randomness.
pub(crate) fn random() -> u128 {
    let mut bytes = [0u8; 16];
    if let Err(error) = getrandom::fill(&mut bytes) {
        panic!("the system gave no random bytes: {error}");
    }
    u128::from_be_bytes(bytes)
}

/// The same source and ID always give the same number (D31). The length prefix keeps
/// `("ab", "c")` and `("a", "bc")` apart.
pub(crate) fn derived(source: &str, id: &str) -> u128 {
    let mut hasher = Sha256::new();
    hasher.update((source.len() as u64).to_be_bytes());
    hasher.update(source.as_bytes());
    hasher.update(id.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    u128::from_be_bytes(bytes)
}

/// Keys are stored big-endian, so byte order is number order and `ORDER BY key`
/// matches the reference answer (D49).
pub(crate) fn blob(raw: u128) -> [u8; 16] {
    raw.to_be_bytes()
}

pub(crate) fn from_blob(blob: &[u8]) -> Option<u128> {
    <[u8; 16]>::try_from(blob).ok().map(u128::from_be_bytes)
}
