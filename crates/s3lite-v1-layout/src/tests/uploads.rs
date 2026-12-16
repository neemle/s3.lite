//! Node 1C section 4: upload names, upload directories and upload ids.

use super::spelled;
use super::support::{bytes, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;

// stored by the four drive sample volume: deployment, upload name and directory of the upload of `plain/mp-abandoned`
const DEPLOYMENT: &str = "ec71db4e-b81d-4b28-b8b6-3882b0ba8a88";
const UPLOAD: &str = "e6b06728-3028-4093-8bec-0fcb11bd41e5x1794606069612249985";
const HASH: &str = "b5b736db7fd736492b8507cd9bfff3bf0d0c1fe1aca9673171d311c6165c2486";
// base64url without padding of `<DEPLOYMENT>.<UPLOAD>`, made with coreutils
const CLIENT: &str = concat!(
    "ZWM3MWRiNGUtYjgxZC00YjI4LWI4YjYtMzg4MmIwYmE4YTg4LmU2YjA2NzI4LTMwMjgtNDA5My04YmVjLTBmY2IxMWJkNDFlNXgxNzk0",
    "NjA2MDY5NjEyMjQ5OTg1",
);

#[test]
fn an_upload_name_is_its_identifier_and_start_time() {
    let format = layout("");
    let id = bytes("e6b06728-3028-4093-8bec-0fcb11bd41e5");
    assert_eq!(format.upload_name(id, 1_794_606_069_612_249_985), UPLOAD);
    assert_eq!(format.upload_started_ns(UPLOAD), Some(1_794_606_069_612_249_985));
}

#[test]
fn a_name_of_another_form_carries_no_start_time() {
    let format = layout("");
    let uuid = "e6b06728-3028-4093-8bec-0fcb11bd41e5";
    let not_native = [
        uuid.to_string(),
        format!("{uuid}y1700000000123456789"),
        format!("{uuid}x"),
        format!("{uuid}x0"),
        format!("{uuid}x-5"),
        format!("{uuid}x+1"),
        format!("{uuid}x0123"),
        format!("{uuid}xabc"),
        format!("{uuid}x1x2"),
        format!("{uuid}x99999999999999999999999"),
        format!("{}x1700000000123456789", "z".repeat(36)),
        format!("{}\u{e9}x1700000000123456789", &uuid[..35]),
        "upload".to_string(),
        String::new(),
    ];
    for (case, name) in not_native.iter().enumerate() {
        assert_eq!(format.upload_started_ns(name), None, "case {case}");
    }
}

#[test]
fn the_identifier_of_a_start_time_may_be_in_any_letter_case() {
    let format = layout("");
    assert_eq!(
        format.upload_started_ns("E6B06728-3028-4093-8BEC-0FCB11BD41E5x7"),
        Some(7)
    );
}

#[test]
fn an_upload_lies_under_the_hash_of_bucket_and_name() {
    let format = layout(spelled("{v}"));
    assert_eq!(format.upload_set("plain", "mp-abandoned"), HASH);
    assert_eq!(
        format.upload_directory("plain", "mp-abandoned", UPLOAD),
        format!("{HASH}/{UPLOAD}")
    );
    // the joined path is cleaned before it is hashed, and nothing is refused here
    assert_eq!(format.upload_set("plain", "a//./b"), format.upload_set("plain", "a/b"));
    assert_ne!(format.upload_set("plain", "a/"), format.upload_set("plain", "a"));
    assert_eq!(format.upload_directory("plain", "mp-abandoned", ""), HASH);
}

#[test]
fn a_client_gets_the_deployment_and_the_upload_name_in_base64url() {
    let format = layout("");
    assert_eq!(format.upload_id(DEPLOYMENT, UPLOAD), CLIENT);
    assert_eq!(format.upload_of(CLIENT), Ok(Some(UPLOAD.to_string())));
}

#[test]
fn the_name_is_what_follows_the_first_dot_whatever_precedes_it() {
    let format = layout("");
    // base64url texts made with coreutils: `deployment.upload`, `.u`, `d.a.b`, 0xff then `.u`, `d.`, `d.a/b`,
    // `d.` then 0xff
    for (id, name) in [
        ("ZGVwbG95bWVudC51cGxvYWQ", "upload"),
        ("LnU", "u"),
        ("ZC5hLmI", "a.b"),
        ("_y51", "u"),
        ("ZC4", ""),
        ("ZC5hL2I", "a/b"),
        ("ZC7_", "\u{fffd}"),
    ] {
        assert_eq!(format.upload_of(id), Ok(Some(name.to_string())), "{id}");
    }
}

#[test]
fn a_decoded_id_without_a_dot_names_nothing() {
    let format = layout("");
    // `plain`, a byte that is no text, and nothing
    for id in ["cGxhaW4", "_w", ""] {
        assert_eq!(format.upload_of(id), Ok(None), "{id:?}");
    }
}

#[test]
fn an_id_that_is_not_base64url_without_padding_is_malformed() {
    let format = layout("");
    for id in ["YWI=", "a.b", "..", "a/b", "a+b", "x", "u u"] {
        assert_eq!(format.upload_of(id), Err(LayoutError::MalformedUploadId), "{id:?}");
    }
}

#[test]
fn an_upload_name_of_the_older_kind_carries_its_start_time_in_base64url() {
    let format = layout("");
    // base64url texts made with coreutils: `legacyx42`, `legacyx042`, `legacy`, `legacyxz`
    assert_eq!(format.older_upload_started_ns("bGVnYWN5eDQy"), Some(42));
    assert_eq!(format.older_upload_started_ns("bGVnYWN5eDA0Mg"), Some(42));
    for name in ["bGVnYWN5", "bGVnYWN5eHo", "bGVnYWN5eDQy="] {
        assert_eq!(format.older_upload_started_ns(name), None, "{name}");
    }
}
