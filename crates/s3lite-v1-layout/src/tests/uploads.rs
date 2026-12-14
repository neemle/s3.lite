//! Node 1C section 4: upload names, upload directories and upload ids.

use super::support::{bytes, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DeploymentId, LayoutError};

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
    for name in [
        "e6b06728-3028-4093-8bec-0fcb11bd41e5",
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x",
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x+1",
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x-1",
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x1x2",
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x99999999999999999999999",
        "E6B06728-3028-4093-8BEC-0FCB11BD41E5x1",
        "upload",
        "",
    ] {
        assert_eq!(format.upload_started_ns(name), None, "{name}");
    }
}

#[test]
fn an_upload_lies_under_the_hash_of_bucket_and_name() {
    let format = layout("minio");
    let path = format.upload_directory("plain", "mp-abandoned", UPLOAD).unwrap();
    assert_eq!(path, format!(".minio.sys/multipart/{HASH}/{UPLOAD}"));
}

#[test]
fn a_multipart_key_is_one_that_may_be_written_and_is_no_folder() {
    let format = layout("");
    for (key, refusal) in [
        ("folder/", LayoutError::InvalidPath),
        ("/a", LayoutError::InvalidPath),
        ("a//b", LayoutError::InvalidPath),
        (" .. ", LayoutError::InvalidPath),
    ] {
        assert_eq!(format.upload_directory("plain", key, "u"), Err(refusal), "{key}");
    }
    let longer = format!("{}{}", "k/".repeat(512), "n");
    assert_eq!(
        format.upload_directory("plain", &longer, "u"),
        Err(LayoutError::KeyTooLong)
    );
}

#[test]
fn an_upload_directory_takes_only_one_plain_name() {
    let format = layout("");
    for upload in ["", ".", "..", "a/b", "../x", "x/", "a\\b", "..\\x", "a\0"] {
        let refused = format.upload_directory("plain", "key", upload);
        assert_eq!(refused, Err(LayoutError::InvalidPath), "{upload:?}");
    }
    let long = "u".repeat(256);
    assert_eq!(
        format.upload_directory("plain", "key", &long),
        Err(LayoutError::NameTooLong)
    );
    assert_eq!(
        format.upload_directory("ab", "key", "u"),
        Err(LayoutError::InvalidVolume)
    );
}

#[test]
fn a_client_gets_the_deployment_and_the_upload_name_in_base64url() {
    let format = layout("");
    let deployment = format.deployment_id(bytes(DEPLOYMENT));
    assert_eq!(format.upload_id(&deployment, UPLOAD).unwrap(), CLIENT);
    assert_eq!(format.upload_of(CLIENT).unwrap(), UPLOAD);
    assert_eq!(format.upload_id(&deployment, "../x"), Err(LayoutError::InvalidPath));
}

#[test]
fn the_name_is_what_follows_the_first_dot_whatever_precedes_it() {
    let format = layout("");
    // base64url texts made with coreutils: `deployment.upload`, `.u`, `d.a.b`, 0xff then `.u`
    for (id, name) in [
        ("ZGVwbG95bWVudC51cGxvYWQ", "upload"),
        ("LnU", "u"),
        ("ZC5hLmI", "a.b"),
        ("_y51", "u"),
    ] {
        assert_eq!(format.upload_of(id).unwrap(), name, "{id}");
    }
}

#[test]
fn a_decoded_id_without_a_dot_leaves_the_given_text_as_the_name() {
    let format = layout("");
    // `plain`, and a byte that is no text
    for id in ["cGxhaW4", "_w", "plain-directory-name"] {
        assert_eq!(format.upload_of(id).unwrap(), id, "{id}");
    }
    assert_eq!(format.upload_of(&"u".repeat(256)), Err(LayoutError::NameTooLong));
}

#[test]
fn an_id_that_is_not_base64url_without_padding_is_malformed() {
    let format = layout("");
    for id in ["YWI=", "a.b", "..", "a/b", "a+b", "x", "u u"] {
        assert_eq!(format.upload_of(id), Err(LayoutError::MalformedUploadId), "{id:?}");
    }
}

#[test]
fn a_decoded_name_that_is_not_one_plain_segment_is_refused() {
    let format = layout("");
    // base64url texts made with coreutils: `d.`, `d..`, `d...`, `d.a/b`, `d.a\b`, `d.` then 0xff, and nothing
    for id in ["ZC4", "ZC4u", "ZC4uLg", "ZC5hL2I", "ZC5hXGI", "ZC7_", ""] {
        assert_eq!(format.upload_of(id), Err(LayoutError::InvalidPath), "{id:?}");
    }
}

#[test]
fn a_start_time_is_written_as_a_plain_decimal() {
    let format = layout("");
    for name in [
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x00042",
        "e6b06728-3028-4093-8bec-0fcb11bd41e5x01",
    ] {
        assert_eq!(format.upload_started_ns(name), None, "{name}");
    }
    assert_eq!(
        format.upload_started_ns("e6b06728-3028-4093-8bec-0fcb11bd41e5x0"),
        Some(0)
    );
}

#[test]
fn an_upload_name_of_the_older_kind_carries_its_start_time_in_base64url() {
    let format = layout("");
    // base64url texts made with coreutils: `legacyx42`, `legacyx042`, `legacy`, `legacyxz`
    assert_eq!(format.upload_started_ns("bGVnYWN5eDQy"), Some(42));
    for name in ["bGVnYWN5eDA0Mg", "bGVnYWN5", "bGVnYWN5eHo", "bGVnYWN5eDQy="] {
        assert_eq!(format.upload_started_ns(name), None, "{name}");
    }
}

#[test]
fn an_id_of_the_older_kind_names_the_directory_after_the_dot() {
    let format = layout("");
    // base64url of `node.legacy-upload`
    assert_eq!(format.upload_of("bm9kZS5sZWdhY3ktdXBsb2Fk").unwrap(), "legacy-upload");
}
