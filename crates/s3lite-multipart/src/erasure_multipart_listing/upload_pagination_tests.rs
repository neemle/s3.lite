use super::*;

fn upload(object: &str, upload_id: &str, initiated: Timestamp) -> MultipartInfo {
    MultipartInfo {
        bucket: "photos".to_string(),
        object: object.to_string(),
        upload_id: upload_id.to_string(),
        initiated,
        ..Default::default()
    }
}

#[test]
fn uploads_pagination_sorts_deduplicates_rolls_up_prefixes_and_sets_next_markers() {
    let started = Timestamp::from_unix(20, 0).unwrap();
    let uploads = vec![
        upload("photos/album/second.jpg", "nested-2", started),
        upload("elsewhere/skip.jpg", "outside", started),
        upload("photos/0-one.jpg", "one", started),
        upload("photos/0-one.jpg", "one", started),
        upload("photos/album/first.jpg", "nested-1", started),
    ];
    let page = UploadsPagination {
        prefix: "photos/",
        key_marker: "",
        upload_id_marker: "",
        delimiter: "/",
        max_uploads: 2,
    }
    .paginate(uploads.clone());
    assert_eq!(page.uploads.len(), 1);
    assert_eq!(page.uploads[0].object, "photos/0-one.jpg");
    assert_eq!(page.common_prefixes, ["photos/album/"]);
    assert!(!page.is_truncated, "duplicate uploads count once and nested keys roll up once");

    let first_page = UploadsPagination {
        prefix: "photos/",
        key_marker: "",
        upload_id_marker: "",
        delimiter: "/",
        max_uploads: 1,
    }
    .paginate(uploads);
    assert!(first_page.is_truncated);
    assert_eq!(
        (first_page.next_key_marker.as_str(), first_page.next_upload_id_marker.as_str()),
        ("photos/0-one.jpg", "one")
    );

    let empty = UploadsPagination {
        prefix: "photos/",
        key_marker: "photos/0-one.jpg",
        upload_id_marker: "one",
        delimiter: "/",
        max_uploads: 0,
    }
    .paginate(vec![upload("photos/0-one.jpg", "one", started)]);
    assert!(empty.uploads.is_empty());
    assert!(!empty.is_truncated);
    assert_eq!((empty.key_marker.as_str(), empty.upload_id_marker.as_str()), ("photos/0-one.jpg", "one"));
}

#[test]
fn uploads_pagination_uses_the_encoded_time_marker_for_equal_keys() {
    use base64::Engine;

    let marker_time = Timestamp::from_unix(10, 0).unwrap();
    let uuid = "9f1c6e0e-3b52-4f4e-8c57-0a0f6b0d2b11";
    let boundary_id = format!("photos/a.{uuid}x10000000000");
    let marker = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(boundary_id);
    let result = UploadsPagination {
        prefix: "photos/",
        key_marker: "photos/a",
        upload_id_marker: &marker,
        delimiter: "",
        max_uploads: 10,
    }
    .paginate(vec![
        upload("photos/a", "before-time", Timestamp::from_unix(9, 0).unwrap()),
        upload("photos/a", &marker, marker_time),
        upload("photos/a", &format!("{marker}~"), marker_time),
        upload("photos/a", "earlier-id-after-time", Timestamp::from_unix(11, 0).unwrap()),
        upload("photos/b", "next-key", Timestamp::default()),
    ]);
    let returned: Vec<_> = result.uploads.iter().map(|item| item.upload_id.as_str()).collect();
    let after_marker = format!("{marker}~");
    assert_eq!(returned, [after_marker.as_str(), "earlier-id-after-time", "next-key"]);
    assert!(!result.is_truncated);
}

#[test]
fn uploads_pagination_resumes_after_a_common_prefix_marker() {
    let started = Timestamp::from_unix(20, 0).unwrap();
    let uploads = vec![
        upload("photos/a/a.jpg", "roll-up-a", started),
        upload("photos/a/z.jpg", "roll-up-z", started),
        upload("photos/b.jpg", "after-prefix", started),
    ];
    let pagination = UploadsPagination {
        prefix: "photos/",
        key_marker: "",
        upload_id_marker: "",
        delimiter: "/",
        max_uploads: 1,
    };
    let first = pagination.paginate(uploads.clone());
    assert!(first.uploads.is_empty());
    assert_eq!(first.common_prefixes, ["photos/a/"]);
    assert!(first.is_truncated);
    assert_eq!(first.next_key_marker, "photos/a/");
    assert!(first.next_upload_id_marker.is_empty());

    let resumed = UploadsPagination { key_marker: &first.next_key_marker, ..pagination }.paginate(uploads.clone());
    assert!(resumed.common_prefixes.is_empty());
    assert_eq!(resumed.uploads.len(), 1);
    assert_eq!(resumed.uploads[0].upload_id, "after-prefix");
    assert!(!resumed.is_truncated);

    let after_last = UploadsPagination { key_marker: "photos/b.jpg", ..pagination }.paginate(uploads);
    assert!(after_last.uploads.is_empty());
    assert!(after_last.common_prefixes.is_empty());
    assert!(!after_last.is_truncated);
}
