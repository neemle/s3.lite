
// GetObject - TODO(aead): This function just acts as an adapter for GetObject tests and benchmarks
// since the GetObject method of the ObjectLayer interface has been removed. Once, the
// tests are adjusted to use GetObjectNInfo this function can be removed.
/// GetObjectTarget names the object GetObject reads: the byte range `[startOffset, startOffset + length)` and the
/// ETag the read is conditional on (empty: unconditional).
pub struct GetObjectTarget<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub start_offset: i64,
    pub length: i64,
    pub etag: &'a str,
}
