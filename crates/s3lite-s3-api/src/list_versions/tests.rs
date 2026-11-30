use super::*;
use s3lite_time::Timestamp;
use s3s::dto::EncodingType;
use std::time::{Duration, SystemTime};

fn epoch(secs: u64) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}

#[test]
fn the_version_of_an_unversioned_write_shows_as_null() {
    let plain = ObjectInfo { version_id: String::new(), ..Default::default() };
    assert_eq!(version_id(&plain).as_deref(), Some(NULL_VERSION_ID));
    let versioned = ObjectInfo { version_id: "v-2".to_string(), ..Default::default() };
    assert_eq!(version_id(&versioned).as_deref(), Some("v-2"));
}

#[test]
fn a_delete_marker_is_shown_with_the_encoded_key_the_version_and_the_owner() {
    let view = View::of(Some(&"a/".to_string()), None, Some(&EncodingType::from("url".to_string())), Some(5));
    let object = ObjectInfo {
        name: "a/b c".to_string(),
        version_id: "v-9".to_string(),
        is_latest: true,
        mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
        ..Default::default()
    };
    let marker = marker_of(&view, &object);
    assert_eq!(marker.key.as_deref(), Some("a/b+c"), "the key is shown the way the listing encodes it");
    assert_eq!(marker.version_id.as_deref(), Some("v-9"));
    assert_eq!(marker.is_latest, Some(true));
    assert_eq!(marker.last_modified, Some(epoch(1_700_000_000)));
    assert_eq!(marker.owner.as_ref().and_then(|shown| shown.display_name.clone()).as_deref(), Some("s3lite"));
}

#[test]
fn a_delete_marker_of_an_unversioned_bucket_shows_the_null_version() {
    let view = View::of(None, None, None, None);
    let marker = marker_of(&view, &ObjectInfo { name: "gone".to_string(), ..Default::default() });
    assert_eq!(marker.version_id.as_deref(), Some(NULL_VERSION_ID));
    assert_eq!(marker.key.as_deref(), Some("gone"));
}