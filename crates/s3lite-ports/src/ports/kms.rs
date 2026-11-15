//! KMS port. Replaces Go `kms.conn` (internal/kms/conn.go).
//! TODO(M1.3/M1.8): the trait `conn` is unreachable from outside `internal::kms` (it is shadowed by the private
//! `mod conn;` of the same name), so it cannot be re-exported without editing internal/kms/mod.rs; for now the
//! public `KMS` facade that holds it is re-exported.
pub use s3lite_crypto::internal::kms::KMS;
