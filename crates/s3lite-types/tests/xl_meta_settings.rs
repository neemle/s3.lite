//! The settings an `xl.meta` writer gets from its drive (`XlMetaSettings`): the release stamp every added version
//! carries and the limit of versions per object. The default is what the server has before it starts.
use s3lite_time::Timestamp;
use s3lite_types::cmd::*;

fn version(object: &str, vid: &str, secs: i64) -> FileInfo {
    let mut fi = newFileInfo(object, 2, 2);
    fi.Volume = "bucket".to_string();
    fi.Name = object.to_string();
    fi.VersionID = vid.to_string();
    fi.DataDir = uuid::Uuid::new_v4().to_string();
    fi.Size = 1000;
    fi.ModTime = Timestamp::from_secs_nanos(secs, 0);
    fi.Erasure.Index = 1;
    fi.Parts = vec![ObjectPartInfo { Number: 1, Size: 1000, ActualSize: 1000, ETag: "etag".into(), ..Default::default() }];
    fi
}

fn fileInfoRequest(vid: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "obj", versionID: vid, inclFreeVers: false, allParts: true }
}

fn stamp_of(buf: &[u8], vid: &str) -> u64 {
    let mut x = xlMetaV2::default();
    x.Load(buf).unwrap();
    x.ToFileInfoFor(&fileInfoRequest(vid)).unwrap().WrittenByVersion
}

fn written(settings: XlMetaSettings, vid: &str) -> Vec<u8> {
    let mut x = xlMetaV2::with_settings(settings);
    x.AddVersion(version("obj", vid, 1_700_000_000)).unwrap();
    x.AppendTo(Vec::new()).unwrap()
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
    let mut x = xlMetaV2::with_settings(s);
    for secs in [1_700_000_000, 1_700_000_001] {
        x.AddVersion(version("obj", &uuid::Uuid::new_v4().to_string(), secs)).unwrap();
    }
    let err = x.AddVersion(version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_002)).unwrap_err();
    assert!(s3lite_errkit::has(&err, &StorageError::MaxVersionsExceeded), "{err:#}");
}
