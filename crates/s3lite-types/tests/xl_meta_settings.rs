//! The settings an `xl.meta` writer gets from its drive (`XlMetaSettings`): the release stamp every added version
//! carries and the limit of versions per object. The default is what the server has before it starts.
use s3lite_time::Timestamp;
use s3lite_types::cmd::*;

fn version(object: &str, vid: &str, secs: i64) -> FileInfo {
    let mut fi = new_file_info(object, 2, 2);
    fi.volume = "bucket".to_string();
    fi.name = object.to_string();
    fi.version_id = vid.to_string();
    fi.data_dir = uuid::Uuid::new_v4().to_string();
    fi.size = 1000;
    fi.mod_time = Timestamp::from_secs_nanos(secs, 0);
    fi.erasure.index = 1;
    fi.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    fi
}

fn file_info_request(vid: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "obj", version_id: vid, incl_free_vers: false, all_parts: true }
}

fn stamp_of(buf: &[u8], vid: &str) -> u64 {
    let mut x = XlMetaV2::default();
    x.load(buf).unwrap();
    x.to_file_info_for(&file_info_request(vid)).unwrap().written_by_version
}

fn written(settings: XlMetaSettings, vid: &str) -> Vec<u8> {
    let mut x = XlMetaV2::with_settings(settings);
    x.add_version(version("obj", vid, 1_700_000_000)).unwrap();
    x.append_to(Vec::new()).unwrap()
}

#[test]
fn the_default_settings_are_the_pre_start_server() {
    let s = XlMetaSettings::default();
    assert_eq!((s.version_unix, s.max_versions), (0, i64::MAX));
    let vid = uuid::Uuid::new_v4().to_string();
    assert_eq!(stamp_of(&written(s, &vid), &vid), 0);
}

#[test]
fn a_version_carries_the_stamp_of_the_settings_it_was_written_with() {
    let vid = uuid::Uuid::new_v4().to_string();
    let s = XlMetaSettings { version_unix: 1_700_000_123, ..Default::default() };
    assert_eq!(stamp_of(&written(s, &vid), &vid), 1_700_000_123);
}

#[test]
fn the_limit_of_versions_refuses_the_one_over_it() {
    let s = XlMetaSettings { max_versions: 2, ..Default::default() };
    let mut x = XlMetaV2::with_settings(s);
    for secs in [1_700_000_000, 1_700_000_001] {
        x.add_version(version("obj", &uuid::Uuid::new_v4().to_string(), secs)).unwrap();
    }
    let err = x.add_version(version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_002)).unwrap_err();
    assert!(s3lite_errkit::has(&err, &StorageError::MaxVersionsExceeded), "{err:#}");
}
