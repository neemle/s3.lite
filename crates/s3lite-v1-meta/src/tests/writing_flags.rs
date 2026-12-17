//! The flags of a version header are the server's: a transitioned version uses its data directory unless the server's
//! own lookup finds the status and the restore header says nothing else, because the cleanup of a shared directory
//! counts the versions by this flag.
use super::writing_support::{FIRST, SECOND, info, prefixes, same_add, settings};

const STATUS_KEYS: [&str; 8] = [
    "x-s3lite-internal-transition-status",
    "X-S3lite-Internal-transition-status",
    "X-S3lite-Internal-Transition-Status",
    "x-minio-internal-transition-status",
    "X-Minio-Internal-transition-status",
    "x-acme-internal-transition-status",
    "x-s3lite-internal-Transition-status",
    "x-amz-internal-transition-status",
];

const RESTORES: [&str; 3] = [
    "ongoing-request=\"false\", expiry-date=\"Fri, 01 Jan 2100 00:00:00 GMT\"",
    "ongoing-request=\"false\", expiry-date=\"Fri, 01 Jan 2000 00:00:00 GMT\"",
    "ongoing-request=\"true\"",
];

#[test]
fn a_transition_status_is_found_as_the_server_finds_it() {
    for prefix in prefixes() {
        for key in STATUS_KEYS {
            let mut found = info(FIRST, 100);
            found.metadata.insert(key.to_string(), "complete".to_string());
            same_add(settings(prefix, i64::MAX), &[], &found, key);
            let sibling = same_add(settings(prefix, i64::MAX), &[], &info(SECOND, 50), key);
            same_add(settings(prefix, i64::MAX), &sibling, &found, key);
        }
    }
}

#[test]
fn a_restore_header_is_read_as_the_server_reads_it() {
    for prefix in prefixes() {
        for key in ["x-amz-restore", "X-Amz-Restore"] {
            for restore in RESTORES {
                let mut found = info(FIRST, 100);
                found.transition_status = "complete".to_string();
                found.metadata.insert(key.to_string(), restore.to_string());
                same_add(settings(prefix, i64::MAX), &[], &found, key);
            }
        }
    }
}
