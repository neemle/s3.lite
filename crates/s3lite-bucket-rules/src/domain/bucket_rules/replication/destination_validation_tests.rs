use super::*;

// The validity of a destination is `Bucket != "" || !isValidStorageClass()` as the original has it: a bucket is enough, and
// without one only a class the original does not know passes.
#[test]
fn destination_is_valid_with_a_bucket_or_with_a_storage_class_that_is_not_supported() {
    let destination = parse_destination("arn:aws:s3:::archive").unwrap();
    assert!(destination.ensure_valid("archive").is_ok());
    let other_class = Destination {
        storage_class: "GLACIER".into(),
        ..destination.clone()
    };
    assert!(other_class.is_valid());
    assert!(other_class.ensure_valid("archive").is_ok());
    let class_without_bucket = Destination {
        storage_class: "GLACIER".into(),
        ..Destination::default()
    };
    assert!(class_without_bucket.is_valid());
    let supported_without_bucket = Destination {
        storage_class: "STANDARD".into(),
        ..Destination::default()
    };
    assert!(!supported_without_bucket.is_valid());
    assert_eq!(supported_without_bucket.ensure_valid("archive").unwrap_err().to_string(), "invalid destination");
    assert!(
        Destination {
            storage_class: "STANDARD".into(),
            ..destination
        }
        .ensure_valid("archive")
        .is_ok()
    );
}

#[test]
fn a_destination_arn_of_another_vendor_name_names_the_setting_that_reads_it() {
    let message = parse_destination("arn:acme:replication::id:bucket").unwrap_err().to_string();
    assert!(message.starts_with("invalid destination 'arn:acme:replication::id:bucket' (") && message.contains("VENDOR_COMPAT=acme"), "{message}");
}
