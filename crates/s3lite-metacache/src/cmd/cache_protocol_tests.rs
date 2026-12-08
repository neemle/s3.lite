use super::*;
use crate::DefaultMetacacheHost;
use s3lite_time::Timestamp;
use std::sync::Arc;

#[test]
fn peer_cache_state_and_listing_options_decode_only_their_own_message() {
    let cache = Metacache {
        ended: Timestamp::from_secs_nanos(1_800_000_030, 12),
        started: Timestamp::from_secs_nanos(1_800_000_010, 32),
        last_handout: Timestamp::from_secs_nanos(1_800_000_020, 51),
        last_update: Timestamp::from_secs_nanos(1_800_000_025, 64),
        bucket: "archives".into(),
        id: "listing-1".into(),
        root: "year/".into(),
        filter: "monthly".into(),
        error: "drive disconnected".into(),
        file_not_found: true,
        status: SCAN_STATE_ERROR,
        recursive: true,
        data_version: METACACHE_STREAM_VERSION,
    };
    let options = ListPathOptions {
        id: cache.id.clone(), bucket: cache.bucket.clone(), base_dir: cache.root.clone(),
        prefix: "year/monthly".into(), filter_prefix: cache.filter.clone(), marker: "year/monthly/01".into(),
        limit: 27, ask_disks: "quorum".into(), incl_deleted: true, recursive: false, separator: "/".into(),
        create: true, include_directories: false, transient: true, versioned: true, v1: false,
        stop_disk_at_limit: true, pool: 3, set: 11,
        host: Some(Arc::new(DefaultMetacacheHost)), lifecycle: Some(Arc::new(Default::default())),
        ..Default::default()
    };
    let state = cache.marshal_msg(Vec::new()).unwrap();
    let frame = scan_status_marshal_msg(&SCAN_STATE_STARTED, options.marshal_msg(state.clone()).unwrap()).unwrap();
    let mut read_state = Metacache::default();
    let rest = read_state.unmarshal_msg(&frame).unwrap();
    let mut read_options = ListPathOptions::default();
    let rest = read_options.unmarshal_msg(rest).unwrap();
    let mut previous = SCAN_STATE_NONE;
    assert!(scan_status_unmarshal_msg(&mut previous, rest).unwrap().is_empty());
    assert_eq!(previous, SCAN_STATE_STARTED);
    assert_eq!(serde_json::to_value(cache).unwrap(), serde_json::to_value(read_state).unwrap());
    assert_eq!(serde_json::to_value(&options).unwrap(), serde_json::to_value(&read_options).unwrap());
    assert!(read_options.host.is_none() && read_options.lifecycle.is_none());
    assert!(format!("{read_options}").contains("Marker:\"year/monthly/01\", Limit:27"));

    let options_bytes = options.encode_msg(Vec::new());
    assert!(Metacache::default().unmarshal_msg(&state[..state.len() - 1]).is_err());
    assert!(ListPathOptions::default().unmarshal_msg(&options_bytes[..options_bytes.len() - 1]).is_err());
    assert!(scan_status_unmarshal_msg(&mut previous, &[]).is_err());
    assert_eq!(previous, SCAN_STATE_STARTED);
}

#[test]
fn a_client_resumes_the_named_collection_and_can_request_a_new_cache() {
    let marker = ListPathOptions { id: "cached-archives".into(), pool: 3, set: 11, ..Default::default() }
        .encode_marker("annual/report.pdf");
    let mut resumed = ListPathOptions { marker, ..Default::default() };
    resumed.parse_marker();
    assert_eq!((&*resumed.marker, &*resumed.id, resumed.pool, resumed.set), ("annual/report.pdf", "cached-archives", 3, 11));
    assert!(!resumed.create);

    for marker in [
        ListPathOptions::default().encode_marker("annual/report.pdf"),
        "annual/report.pdf[s3lite_cache:v2,id:cached-archives,p:unknown,skipped]".into(),
        "annual/report.pdf[s3lite_cache:v2,token:legacy,id:cached-archives,s:unknown]".into(),
    ] {
        let mut listing = ListPathOptions { marker, ..Default::default() };
        listing.parse_marker();
        assert_eq!(listing.marker, "annual/report.pdf");
        assert!(listing.create);
        assert!(uuid::Uuid::parse_str(&listing.id).is_ok());
    }
}

#[test]
fn marker_syntax_in_an_object_name_does_not_imply_a_cache_when_the_tag_is_incomplete() {
    for object in ["annual/report.pdf", "annual/report.pdf[s3lite_cache:v1]", "record][s3lite_cache:v2"] {
        let mut listing = ListPathOptions { marker: object.into(), ..Default::default() };
        listing.parse_marker();
        assert_eq!(listing.marker, object);
        assert!(listing.id.is_empty());
        assert!(!listing.create);
    }
}

#[test]
fn a_peer_reply_with_a_delimiter_in_its_id_retains_the_current_marker_encoding() {
    let reply = Metacache { id: "remote,cache".into(), ..Default::default() }.encode_msg(Vec::new());
    let mut cached = Metacache::default();
    cached.unmarshal_msg(&reply).unwrap();
    let options = ListPathOptions { id: cached.id, pool: 1, set: 2, ..Default::default() };
    assert_eq!(options.encode_marker("rollup"), "rollup[s3lite_cache:v2,id:remote,cache,p:1,s:2]");
}
