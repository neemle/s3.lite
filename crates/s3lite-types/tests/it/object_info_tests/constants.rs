
/// A size that encrypts to `plain` bytes of payload: header and tag are 32 bytes around it.
pub(super) const SEALED_OVERHEAD: i64 = 32;
