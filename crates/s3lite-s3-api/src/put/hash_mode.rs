
/// How the hash reader of the stored stream is set up beyond the size and digests.
#[derive(Clone, Copy)]
pub(crate) struct HashMode {
    /// A client checksum is only registered, not verified (the stream is of unknown size, e.g. compressed parts).
    pub ignore_checksum_value: bool,
    /// The write belongs to an SSE-KMS object: a random ETag stands for the MD5.
    pub kms: bool,
}
