//! Golden tests for the non-object-data part of .<vendor>.sys written by the reference server (DOS-83
//! volume switch). tests/fixtures/reference_iam/vol_plain.tgz and vol_kms.tgz are two 4-drive deployments
//! (EC 2+2) created with the reference binary built from the reference tree: users, groups, policies,
//! service accounts, STS, bucket configuration, config.json, config history, tier config. vol_kms was
//! created with S3LITE_KMS_SECRET_KEY so every IAM/config file is encrypted with config.EncryptBytes.
//!
//! Each file is read back through xl.meta + bitrot + Reed-Solomon (inline data), decoded with the Rust
//! types and re-encoded: JSON files must come out byte identical to what the reference wrote (so the
//! reference reads what Rust writes), msgp files byte identical or canonically equal.

//! Golden tests for the non-object-data part of .<vendor>.sys written by the reference server (DOS-83
//! volume switch). tests/fixtures/reference_iam/vol_plain.tgz and vol_kms.tgz are two 4-drive deployments
//! (EC 2+2) created with the reference binary built from the reference tree: users, groups, policies,
//! service accounts, STS, bucket configuration, config.json, config history, tier config. vol_kms was
//! created with S3LITE_KMS_SECRET_KEY so every IAM/config file is encrypted with config.EncryptBytes.
//!
//! Each file is read back through xl.meta + bitrot + Reed-Solomon (inline data), decoded with the Rust
//! types and re-encoded: JSON files must come out byte identical to what the reference wrote (so the
//! reference reads what Rust writes), msgp files byte identical or canonically equal.
#[path = "../golden_common/mod.rs"]
mod golden_common;

#[path = "../vendor_fixture/mod.rs"]
mod vendor_fixture;
mod read_format;
mod assert_config;
mod legacy_files;
mod vol;
mod drive_entry;
mod constants;
mod kms_ref;
mod iam_volume_check;

