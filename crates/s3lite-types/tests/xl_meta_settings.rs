//! The settings an `xl.meta` writer gets from its drive (`XlMetaSettings`): the release stamp every added version
//! carries and the limit of versions per object. The default is what the server has before it starts.
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, FileInfoRequest, ObjectPartInfo, XlMetaSettings, XlMetaV2, new_file_info};
use s3lite_types::cmd::storage_errors::StorageError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

fn version(object: &str, vid: &str, secs: i64) -> FileInfo {
    let mut file_info = new_file_info(object, 2, 2);
    file_info.volume = "bucket".to_string();
    file_info.name = object.to_string();
    file_info.version_id = vid.to_string();
    file_info.data_dir = uuid::Uuid::new_v4().to_string();
    file_info.size = 1000;
    file_info.mod_time = Timestamp::from_secs_nanos(secs, 0);
    file_info.erasure.index = 1;
    file_info.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    file_info
}

fn file_info_request(vid: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "obj", version_id: vid, incl_free_vers: false, all_parts: true }
}

fn stamp_of(buffer: &[u8], version_id: &str) -> u64 {
    let mut x = XlMetaV2::default();
    x.load(buffer).unwrap();
    x.to_file_info_for(&file_info_request(version_id)).unwrap().written_by_version
}

fn written(settings: XlMetaSettings, version_id: &str) -> Vec<u8> {
    let mut x = XlMetaV2::with_settings(settings);
    x.add_version(version("obj", version_id, 1_700_000_000)).unwrap();
    x.append_to(Vec::new()).unwrap()
}

#[test]
fn the_default_settings_are_the_pre_start_server() {
    let xl_meta_settings = XlMetaSettings::default();
    assert_eq!((xl_meta_settings.version_unix, xl_meta_settings.max_versions), (0, i64::MAX));
    let version_id = uuid::Uuid::new_v4().to_string();
    assert_eq!(stamp_of(&written(xl_meta_settings, &version_id), &version_id), 0);
}

#[test]
fn a_version_carries_the_stamp_of_the_settings_it_was_written_with() {
    let version_id = uuid::Uuid::new_v4().to_string();
    let xl_meta_settings = XlMetaSettings { version_unix: 1_700_000_123, ..Default::default() };
    assert_eq!(stamp_of(&written(xl_meta_settings, &version_id), &version_id), 1_700_000_123);
}

#[test]
fn the_limit_of_versions_refuses_the_one_over_it() {
    let xl_meta_settings = XlMetaSettings { max_versions: 2, ..Default::default() };
    let mut x = XlMetaV2::with_settings(xl_meta_settings);
    for secs in [1_700_000_000, 1_700_000_001] {
        x.add_version(version("obj", &uuid::Uuid::new_v4().to_string(), secs)).unwrap();
    }
    let error = x.add_version(version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_002)).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::MaxVersionsExceeded), "{error:#}");
}
