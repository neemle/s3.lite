//! The one SigV4 verifier outside s3s.
//!
//! The S3 surface is verified by s3s (header, presigned, POST policy and aws-chunked streams, SigV2 included). Three surfaces
//! still verify a signature themselves: the admin REST API (and KMS and the batch submission, which authenticate like it),
//! and STS AssumeRole. All of them take a header-signed SigV4 request: the admin REST API signs for the service `s3` with
//! the payload hash the client declares in `x-amz-content-sha256`, STS for the service `sts` with the hash of the form body.
//! No surface accepts a presigned query or SigV2 there, so this verifier has neither.
//!
//! The parser, the canonical request, the string to sign and the signature come from the maintained crate `s3s-sigv4`; this
//! module is the glue: the request head as [`ReqHead`] in, the credentials of the access key (with the checks of its session
//! token and claims) and the API error code out.
pub mod credentials;
pub mod header;
pub mod region;


pub use region::{credential_region, signed_region};
pub use crate::cmd::{Payload, Scope, check_claims_from_token, check_key_valid, region_matches, signed_header_names, verify_header_v4};
pub use credentials::{check_claims_from_token, check_key_valid};
pub use header::{Payload, Scope, signed_header_names, verify_header_v4};
pub use region::{credential_region, region_matches, signed_region};
