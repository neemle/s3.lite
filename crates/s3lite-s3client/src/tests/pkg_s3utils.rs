//! `pkg::s3utils`: endpoint classification, bucket and object name validation, path/query encoding.
use s3lite_kernel::domain::kernel::bucketname::{
    check_valid_bucket_name, check_valid_bucket_name_strict, is_valid_bucket_name,
    is_valid_bucket_name_strict,
};
use base64::Engine as _;

const INVALID_BUCKET_CASES: [(&str, &str); 7] = [
    ("", "Bucket name cannot be empty"),
    ("  ", "Bucket name cannot be empty"),
    ("ab", "Bucket name cannot be shorter than 3 characters"),
    ("1.2.3.4", "Bucket name cannot be an ip address"),
    ("a..b", "Bucket name contains invalid characters"),
    ("a.-b", "Bucket name contains invalid characters"),
    ("a-.b", "Bucket name contains invalid characters"),
];

fn assert_valid_bucket_names() {
    for ok in ["abc", "my-bucket", "my.bucket", "A1b", &"a".repeat(63)] {
        assert!(is_valid_bucket_name(ok), "{}", ok);
        assert!(check_valid_bucket_name(ok).is_ok());
    }
}

fn assert_invalid_bucket_names() {
    for (name, message) in INVALID_BUCKET_CASES {
        assert_eq!(check_valid_bucket_name(name).unwrap_err().to_string(), message, "{name:?}");
        assert!(!is_valid_bucket_name(name));
    }
}

fn assert_strict_bucket_names() {
    // lenient mode accepts upper case and underscores, strict does not
    assert!(is_valid_bucket_name("My_Bucket"));
    assert!(!is_valid_bucket_name_strict("My_Bucket"));
    assert!(check_valid_bucket_name_strict("My_Bucket").is_err());
    assert!(is_valid_bucket_name_strict("my-bucket.1"));
    assert!(check_valid_bucket_name_strict("a..b").is_err());
}

#[test]
fn bucket_name_rules() {
    assert_valid_bucket_names();
    assert_invalid_bucket_names();
    assert_eq!(check_valid_bucket_name(&"a".repeat(64)).unwrap_err().to_string(), "Bucket name cannot be longer than 63 characters");
    assert!(check_valid_bucket_name("bad$name").is_err());
    assert!(check_valid_bucket_name("-abc").is_err());
    assert_strict_bucket_names();
}

