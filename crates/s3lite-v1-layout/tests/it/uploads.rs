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
    assert_eq!(layout.upload_started_ns(&layout.upload_name([1; 16], 0)), None);
}

#[test]
fn a_name_of_the_older_kind_still_says_when_it_started() {
    let layout = V1Layout::default();
    assert_eq!(layout.older_upload_started_ns(&encoded(b"whateverx42")), Some(42));
    assert_eq!(layout.older_upload_started_ns(&encoded(b"onexmorex42")), None);
    assert_eq!(layout.upload_started_ns(&encoded(b"whateverx42")), None);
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
    ];
    for name in names {
        assert_eq!(layout.upload_started_ns(&name), None, "{name}");
        assert_eq!(layout.older_upload_started_ns(&name), None, "{name}");
    }
}

#[test]
fn the_uploads_of_one_key_share_a_directory_named_by_its_hash() {
    let layout = V1Layout::default();
    let hash: String = Sha256::digest(b"bucket/a/key")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(layout.upload_set("bucket", "a/key"), hash);
    assert_eq!(
        layout.upload_directory("bucket", "a/key", UPLOAD),
        format!("{hash}/{UPLOAD}")
    );
}

#[test]
fn the_id_given_to_a_client_leads_back_to_the_upload() {
    let layout = V1Layout::default();
    let id = layout.upload_id("node", UPLOAD);
    assert_eq!(id, encoded(format!("node.{UPLOAD}").as_bytes()));
    assert_eq!(layout.upload_of(&id), Ok(Some(UPLOAD.to_string())));
}

#[test]
fn an_id_without_a_dot_names_nothing_and_a_broken_one_is_malformed() {
    let layout = V1Layout::default();
    assert_eq!(layout.upload_of(&encoded(b"plain")), Ok(None));
    assert_eq!(layout.upload_of("!!"), Err(LayoutError::MalformedUploadId));
}
