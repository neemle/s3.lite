use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;
use s3lite_v1_layout::V1Layout;
use sha2::{Digest, Sha256};

const UPLOAD: &str = "abababab-abab-abab-abab-ababababababx17";

fn encoded(text: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(text)
}

#[test]
fn an_upload_is_named_by_its_id_and_start_time() {
    let layout = V1Layout::default();
    assert_eq!(layout.upload_name([0xab; 16], 17), UPLOAD);
    assert_eq!(layout.upload_started_ns(UPLOAD), Some(17));
    assert_eq!(layout.upload_started_ns(&layout.upload_name([1; 16], 0)), Some(0));
}

#[test]
fn a_name_of_the_older_kind_still_says_when_it_started() {
    let layout = V1Layout::default();
    assert_eq!(layout.upload_started_ns(&encoded(b"whateverx42")), Some(42));
}

#[test]
fn a_name_that_holds_no_start_time_says_none() {
    let layout = V1Layout::default();
    let other = "abababab-abab-abab-abab-abababababab";
    let names = [
        "!!".to_string(),
        format!("{other}x007"),
        format!("{other}x-1"),
        format!("{other}x"),
        "not-an-idx5".to_string(),
        encoded(b"no start"),
        encoded(&[0xff, b'x', b'1']),
    ];
    for name in names {
        assert_eq!(layout.upload_started_ns(&name), None, "{name}");
    }
}

#[test]
fn the_uploads_of_one_key_share_a_directory_named_by_its_hash() {
    let layout = V1Layout::default();
    let hash: String = Sha256::digest(b"bucket/a/key").iter().map(|byte| format!("{byte:02x}")).collect();
    let directory = layout.upload_directory("bucket", "a/key", UPLOAD);
    assert_eq!(directory, Ok(format!(".s3lite.sys/multipart/{hash}/{UPLOAD}")));
}

#[test]
fn an_upload_directory_is_made_only_for_a_key_that_can_be_written() {
    let layout = V1Layout::default();
    let long = "a/".repeat(600);
    let cases = [
        ("bucket", "folder/", UPLOAD, LayoutError::InvalidPath),
        ("bucket", "a/../b", UPLOAD, LayoutError::InvalidPath),
        ("bucket", long.trim_end_matches('/'), UPLOAD, LayoutError::KeyTooLong),
        ("ab", "key", UPLOAD, LayoutError::InvalidVolume),
        ("bucket", "key", "a/b", LayoutError::InvalidPath),
    ];
    for (bucket, key, upload, refused) in cases {
        assert_eq!(layout.upload_directory(bucket, key, upload), Err(refused), "{bucket} {key} {upload}");
    }
}

#[test]
fn the_id_given_to_a_client_leads_back_to_the_upload() {
    let layout = V1Layout::default();
    let deployment = layout.deployment_id([2; 16]);
    let id = layout.upload_id(&deployment, UPLOAD).expect("a plain name");
    assert_eq!(id, encoded(format!("{}.{UPLOAD}", deployment.text).as_bytes()));
    assert_eq!(layout.upload_of(&id), Ok(UPLOAD.to_string()));
}

#[test]
fn an_id_without_a_dot_is_taken_as_the_name_itself() {
    let layout = V1Layout::default();
    let id = encoded(b"plain");
    assert_eq!(layout.upload_of(&id), Ok(id.clone()));
}

#[test]
fn an_id_or_name_that_could_leave_the_directory_is_refused() {
    let layout = V1Layout::default();
    let deployment = layout.deployment_id([2; 16]);
    let long = "a".repeat(256);
    for (name, refused) in [("", LayoutError::InvalidPath), ("..", LayoutError::InvalidPath), (long.as_str(), LayoutError::NameTooLong)] {
        assert_eq!(layout.upload_id(&deployment, name), Err(refused));
    }
    assert_eq!(layout.upload_of("!!"), Err(LayoutError::MalformedUploadId));
    assert_eq!(layout.upload_of(&encoded(b"d.a/b")), Err(LayoutError::InvalidPath));
    assert_eq!(layout.upload_of(&encoded(&[b'd', b'.', 0xff])), Err(LayoutError::InvalidPath));
}
