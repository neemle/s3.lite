//! The one place an HMAC is keyed.

/// A MAC of type `M` under `key`. HMAC takes keys of any length: keying one never fails, which is why this does not return a
/// result.
pub(crate) fn keyed_mac<M: hmac::KeyInit>(key: &[u8]) -> M {
    M::new_from_slice(key).expect("HMAC accepts keys of any length")
}
