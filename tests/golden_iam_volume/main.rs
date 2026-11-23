//! Golden tests for the non-object-data part of .minio.sys written by the real Go server (DOS-83 volume
//! switch). tests/fixtures/go_iam/vol_plain.tgz and vol_kms.tgz are two 4-drive deployments (EC 2+2)
//! created by scripts/gen_go_iam.sh with the Go binary built from go-src: users, groups, policies,
//! service accounts, STS, bucket configuration, config.json, config history, tier config. vol_kms was
//! created with S3LITE_KMS_SECRET_KEY so every IAM/config file is encrypted with config.EncryptBytes.
//!
//! Each file is read back through xl.meta + bitrot + Reed-Solomon (inline data), decoded with the Rust
//! types and re-encoded: JSON files must come out byte identical to what Go wrote (so Go reads what
//! Rust writes), msgp files byte identical or canonically equal.

//! Golden tests for the non-object-data part of .minio.sys written by the real Go server (DOS-83 volume
//! switch). tests/fixtures/go_iam/vol_plain.tgz and vol_kms.tgz are two 4-drive deployments (EC 2+2)
//! created by scripts/gen_go_iam.sh with the Go binary built from go-src: users, groups, policies,
//! service accounts, STS, bucket configuration, config.json, config history, tier config. vol_kms was
//! created with S3LITE_KMS_SECRET_KEY so every IAM/config file is encrypted with config.EncryptBytes.
//!
//! Each file is read back through xl.meta + bitrot + Reed-Solomon (inline data), decoded with the Rust
//! types and re-encoded: JSON files must come out byte identical to what Go wrote (so Go reads what
//! Rust writes), msgp files byte identical or canonically equal.
#[path = "../golden_common/mod.rs"]
mod golden_common;

mod read_format;
mod assert_config;
mod legacy_files;
mod vol;
mod drive_entry;
mod constants;
mod kms_ref;
mod iam_volume_check;

use read_format::{iam_file, must_read, normalize_nulls, own_state, read_obj_meta, same_json, volume};
use assert_config::{assert_config_history, assert_config_semantic_roundtrip};
use legacy_files::{tier_manager_over};
use vol::{Vol};
use drive_entry::{DriveEntry};
use constants::{VOLS};
use kms_ref::{KmsRef};
use iam_volume_check::{IamVolumeCheck};
