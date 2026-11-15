//! Header names this crate reads. Copies of the constants of the HTTP layer (`internal::http::headers`):
//! this crate sits at the same rank and must not depend on the HTTP crate; the root crate pins the two
//! spellings together with a parity test.
pub const ContentMD5: &str = "Content-Md5";
pub const AmzTrailer: &str = "X-Amz-Trailer";
pub const AmzChecksumAlgo: &str = "x-amz-checksum-algorithm";
pub const AmzChecksumCRC32: &str = "x-amz-checksum-crc32";
pub const AmzChecksumCRC32C: &str = "x-amz-checksum-crc32c";
pub const AmzChecksumSHA1: &str = "x-amz-checksum-sha1";
pub const AmzChecksumSHA256: &str = "x-amz-checksum-sha256";
pub const AmzChecksumCRC64NVME: &str = "x-amz-checksum-crc64nvme";
pub const AmzChecksumMode: &str = "x-amz-checksum-mode";
pub const AmzChecksumType: &str = "x-amz-checksum-type";
pub const AmzChecksumTypeFullObject: &str = "FULL_OBJECT";
pub const AmzChecksumTypeComposite: &str = "COMPOSITE";
