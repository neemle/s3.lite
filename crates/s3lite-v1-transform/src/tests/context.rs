use super::support::{HERE, transform};
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::{KmsContext, ObjectAddress, SseKind};

fn context(pairs: &[(&str, &str)]) -> KmsContext {
    let owned = |(name, value): &(&str, &str)| ((*name).to_string(), (*value).to_string());
    pairs.iter().map(owned).collect()
}

fn text(given: &KmsContext) -> String {
    String::from_utf8(transform().context_bytes(given)).expect("utf-8")
}

#[test]
fn an_empty_context_is_an_empty_object() {
    assert_eq!(text(&KmsContext::new()), "{}");
}

#[test]
fn entries_are_ordered_by_the_bytes_of_their_names() {
    let given = context(&[("b", "2"), ("é", "4"), ("B", "1"), ("z", "3")]);
    assert_eq!(text(&given), r#"{"B":"1","b":"2","z":"3","é":"4"}"#);
}

#[test]
fn names_and_values_are_escaped_as_the_associated_data_needs() {
    let given = context(&[("a\"\\", "\n\r\t\u{1}\u{8}<>&\u{2028}\u{2029}\u{7f}é")]);
    let value = "\\n\\r\\t\\u0001\\u0008\\u003c\\u003e\\u0026\\u2028\\u2029\u{7f}é";
    assert_eq!(text(&given), format!("{{\"a\\\"\\\\\":\"{value}\"}}"));
}

#[test]
fn a_managed_key_is_asked_with_the_object_path_under_the_bucket_name() {
    let asked = transform().kms_context(SseKind::Managed, &context(&[("team", "a")]), HERE);
    assert_eq!(asked, Some(context(&[("photos", "photos/2026/cat.txt")])));
}

#[test]
fn a_named_key_is_asked_with_the_client_entries_and_the_object_path() {
    let asked = transform().kms_context(SseKind::Kms, &context(&[("team", "a")]), HERE);
    assert_eq!(
        asked,
        Some(context(&[("team", "a"), ("photos", "photos/2026/cat.txt")]))
    );
    let given = context(&[("photos", "mine")]);
    assert_eq!(transform().kms_context(SseKind::Kms, &given, HERE), Some(given.clone()));
}

#[test]
fn a_path_keeps_the_climbs_above_its_start() {
    let climbing = ObjectAddress {
        bucket: "photos",
        object: "../../other",
    };
    assert_eq!(
        transform().kms_context(SseKind::Kms, &KmsContext::new(), climbing),
        Some(context(&[("photos", "../other")]))
    );
}

#[test]
fn a_client_key_asks_no_key_service() {
    assert_eq!(
        transform().kms_context(SseKind::Customer, &KmsContext::new(), HERE),
        None
    );
}
