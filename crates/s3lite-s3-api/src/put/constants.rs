
/// Below this size an object is stored as it is, whatever the compression settings say.
pub(crate) const MIN_COMPRESSIBLE_SIZE: i64 = 4096;

/// The SHA-256 of the empty body, which broken clients declare for a body they send.
pub(super) const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
