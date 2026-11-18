//! `S3LITE_KMS_REPLICATE_KEYID=off` switches the replication of KMS key IDs off. The setting is read once per
//! process, so this check owns a test binary: the default (on) is checked by `tests/it/knobs.rs`.
use s3lite_crypto::internal::kms::{replicate_key_id, ENV_KMS_REPLICATE_KEY_ID};

#[test]
fn key_ids_are_not_replicated_when_the_variable_says_off_in_any_case() {
    s3lite_kernel::pkg::envname::set_var(ENV_KMS_REPLICATE_KEY_ID, "OfF");
    assert!(!replicate_key_id());
}
