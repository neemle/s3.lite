use super::*;

#[test]
fn destination_requires_both_a_bucket_and_a_supported_storage_class() {
    let destination = parse_destination("arn:aws:s3:::archive").unwrap();
    assert!(destination.ensure_valid("archive").is_ok());
    let invalid_class = Destination {
        storage_class: "GLACIER".into(),
        ..destination.clone()
    };
    assert!(!invalid_class.is_valid());
    assert_eq!(
        invalid_class.ensure_valid("archive").unwrap_err().to_string(),
        "invalid destination"
    );
    let missing_bucket = Destination {
        storage_class: "GLACIER".into(),
        ..Destination::default()
    };
    assert!(!missing_bucket.is_valid());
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
