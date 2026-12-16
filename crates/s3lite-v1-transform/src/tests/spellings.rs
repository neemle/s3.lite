//! Which spelling of an encryption entry is read.

use super::spelled;
use super::entries::{CUSTOMER, IV, PREFIX, base, named, read, record};
use super::support::transform_named;
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::SseKind;

#[test]
fn the_alternate_naming_writes_its_prefix_and_either_name_is_read_in_the_capitalised_form() {
    let alternate = transform_named(spelled("{v}"), spelled("{V}"));
    let written = alternate
        .encryption_entries(&record(SseKind::Customer))
        .expect("entries");
    assert_eq!(written, named(spelled("X-{V}-Internal-"), &base(CUSTOMER)));
    for prefix in ["X-S3lite-Internal-", spelled("X-{V}-Internal-")] {
        let stored = named(prefix, &base(CUSTOMER));
        assert_eq!(read(&stored), Ok(Some(record(SseKind::Customer))), "{prefix}");
        assert_eq!(alternate.read_encryption(&stored), read(&stored), "{prefix}");
    }
}

#[test]
fn an_encryption_entry_of_any_other_casing_is_not_read() {
    let others = [
        "x-s3lite-internal-",
        spelled("x-{v}-internal-"),
        spelled("X-{U}-Internal-"),
        "X-s3lite-Internal-",
        "X-S3lite-internal-",
    ];
    for prefix in others {
        assert_eq!(read(&named(prefix, &base(CUSTOMER))), Ok(None), "{prefix}");
    }
    let mut stored = named("x-s3lite-internal-", &[(IV, "not base64".to_string())]);
    stored.extend(named(PREFIX, &base(CUSTOMER)));
    assert_eq!(read(&stored), Ok(Some(record(SseKind::Customer))));
}

#[test]
fn of_two_names_the_default_one_is_read_whatever_is_configured() {
    let mut stored = named(spelled("X-{V}-Internal-"), &[(IV, "not base64".to_string())]);
    stored.extend(named(PREFIX, &base(CUSTOMER)));
    let alternate = transform_named(spelled("{v}"), spelled("{V}"));
    let wanted = Ok(Some(record(SseKind::Customer)));
    assert_eq!(alternate.read_encryption(&stored), wanted);
    assert_eq!(read(&stored), wanted);
}

#[test]
fn without_the_default_name_the_first_key_in_byte_order_is_read() {
    let mut stored = named(spelled("X-{V}-Internal-"), &[(IV, "not base64".to_string())]);
    stored.extend(named("X-Acme-Internal-", &base(CUSTOMER)));
    let alternate = transform_named(spelled("{v}"), spelled("{V}"));
    let wanted = Ok(Some(record(SseKind::Customer)));
    assert_eq!(alternate.read_encryption(&stored), wanted);
    stored.reverse();
    assert_eq!(alternate.read_encryption(&stored), wanted);
}
