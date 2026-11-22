//! Items lowered out of `cmd/sigv4_verify/mod` so that the crates form a DAG (services split, phase A).



/// A check that ends in an API error code.
pub(crate) type Verdict<T> = std::result::Result<T, s3lite_types::reloc::api_errors::APIErrorCode>;
