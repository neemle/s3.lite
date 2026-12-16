//! The KMS key filter of a key rotation job: it lists the versions written with that key.
#![warn(unused_must_use)]
use super::*;

fn file(metadata: &[(&str, &str)]) -> FileInfo {
    FileInfo { metadata: metadata.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

const KMS_ID: &str = "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id";

#[test]
fn the_kms_filter_of_a_rotation_leaves_out_only_a_version_written_with_another_key() {
    let rule = BatchKeyRotateFilter { kms_key_id: "rotate".to_string(), ..Default::default() };
    assert!(rule.selects(&file(&[(KMS_ID, "rotate")])));
    assert!(rule.selects(&file(&[(KMS_ID, "arn:aws:kms:rotate")])));
    assert!(!rule.selects(&file(&[(KMS_ID, "other")])));
    assert!(rule.selects(&file(&[])), "a version without a recorded key is taken, as by the original server");
}

#[test]
fn a_rotation_rule_without_a_kms_key_lists_every_version_of_the_walk() {
    assert!(BatchKeyRotateFilter::default().selects(&file(&[])));
    assert!(BatchKeyRotateFilter::default().selects(&file(&[(KMS_ID, "any")])));
}