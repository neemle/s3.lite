//! Server-side encryption of objects: the keys of the three kinds (SSE-C of the client, SSE-S3 and SSE-KMS of the KMS) sealed
//! into the metadata, the streams encrypted and decrypted again, the ETags and ranges of encrypted objects, and the rotation of
//! the keys.

mod constants;
mod headers_key;
mod encrypted_object;
mod request_object;
mod sse_faults;
mod gaps;
mod ranged_sse_read_tests;
mod compression_index_tests;
mod encrypted_compressed_range_tests;

