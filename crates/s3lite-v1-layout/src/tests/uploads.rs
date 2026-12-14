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
fn the_hash_of_an_upload_is_of_the_stored_name() {
    let format = layout("");
    // sha256 of `plain/folder__XLDIR__`, made with coreutils
    let hash = "5a30104a74dc2a9be3a3c3aae3a74bd4d95ddb28a6d2bfd41a5d369bebd12527";
    let folder = format.upload_directory("plain", "folder/", "u").unwrap();
    assert_eq!(folder, format!(".s3lite.sys/multipart/{hash}/u"));
}

#[test]
fn an_upload_directory_takes_only_clean_names() {
    let format = layout("");
    for upload in ["", ".", "..", "a/b", "../x", "x/"] {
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
    assert_eq!(
        format.upload_directory("plain", "a//b", "u"),
        Err(LayoutError::InvalidPath)
    );
}

#[test]
fn a_client_gets_the_deployment_and_the_upload_name_in_base64url() {
    let format = layout("");
    let deployment = DeploymentId(bytes(DEPLOYMENT));
    assert_eq!(format.upload_id(deployment, UPLOAD).unwrap(), CLIENT);
    assert_eq!(format.upload_of(CLIENT).unwrap(), UPLOAD);
    assert_eq!(format.upload_id(deployment, "../x"), Err(LayoutError::InvalidPath));
}

#[test]
fn an_id_that_does_not_decode_to_that_form_names_the_directory_itself() {
    let format = layout("");
    for id in [
        UPLOAD,
        "plain-directory-name",
        // padded base64url
        "YWI=",
        // decodes to `deployment.upload`, neither part of the form
        "ZGVwbG95bWVudC51cGxvYWQ",
        // decodes to `../..`
        "Li4vLi4",
        // decodes to bytes that are no text
        "_w",
    ] {
        assert_eq!(format.upload_of(id).unwrap(), id, "{id}");
    }
}

#[test]
fn an_id_that_is_no_clean_name_is_refused() {
    let format = layout("");
    for id in ["", ".", "..", "../x", "a/b", "/etc"] {
        assert_eq!(format.upload_of(id), Err(LayoutError::InvalidPath), "{id:?}");
    }
    assert_eq!(format.upload_of(&"u".repeat(256)), Err(LayoutError::NameTooLong));
}

#[test]
fn an_id_whose_upload_is_not_of_the_form_names_the_directory_itself() {
    // base64url of `<DEPLOYMENT>.upload`, made with coreutils
    let id = "ZWM3MWRiNGUtYjgxZC00YjI4LWI4YjYtMzg4MmIwYmE4YTg4LnVwbG9hZA";
    assert_eq!(layout("").upload_of(id).unwrap(), id);
}
