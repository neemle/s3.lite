//! The mark a replication reset left on an object (`X-<name>-Replication-Reset-Status`) is bookkeeping: it is in no reply, in
//! whichever spelling the volume holds it.
use super::api_headers::user_defined_header;

#[test]
fn the_reset_mark_of_the_product_is_no_reply_header() {
    for key in ["X-S3lite-Replication-Reset-Status", "x-s3lite-replication-reset-status"] {
        assert_eq!(user_defined_header(key, "2024;reset-0"), None, "{key}");
    }
    assert!(user_defined_header("X-Amz-Meta-Replication-Reset-Status", "kept").is_some(), "user metadata of that name is the client's");
    assert!(user_defined_header("X-Other-Replication-Reset-Status", "kept").is_some(), "the name of no server of this process");
}
