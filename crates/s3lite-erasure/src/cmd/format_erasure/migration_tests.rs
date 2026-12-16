use super::{
    FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1, FormatErasureV3, check_format_erasure_value,
    check_format_erasure_values, format_erasure_migrate, format_erasure_migrate_v1_to_v2, format_erasure_v3_check,
    format_get_backend_erasure_version, get_format_erasure_in_quorum, new_format_erasure_v3,
};
use crate::env::{DefaultEngineHost, EngineHost};
use crate::prelude::Result;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE;
use s3lite_types::reloc::misc::must_get_uuid;
use std::{fs, path::PathBuf, sync::Mutex};

const V1: &[u8] = br#"{"version":"1","format":"xl","xl":{"version":"1","drive":"one","jbod":["one","two"]}}"#;
const V2: &[u8] = br#"{"version":"1","format":"xl","xl":{"version":"2","this":"two","sets":[["one","two"]],"distributionAlgo":"CRCMOD"}}"#;

struct FormatDirectory(PathBuf);

impl FormatDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("erasure-format-{}", must_get_uuid()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn format_path(&self) -> PathBuf {
        self.0
            .join(DefaultEngineHost.sys_dirs().meta())
            .join(FORMAT_CONFIG_FILE)
    }

    fn write(&self, data: &[u8]) {
        let path = self.format_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn migrate(&self, host: &dyn EngineHost) -> Result<(Vec<u8>, fs::Metadata)> {
        format_erasure_migrate(self.0.to_str().unwrap(), host)
    }
}

impl Drop for FormatDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn migrates_the_original_drive_order_and_moves_legacy_multipart_data() {
    let host = DefaultEngineHost;
    let disk = FormatDirectory::new();
    disk.write(V1);
    let dirs = host.sys_dirs();
    let multipart = disk.0.join(dirs.multipart());
    fs::create_dir_all(&multipart).unwrap();
    fs::write(multipart.join("upload"), b"old multipart data").unwrap();

    let (bytes, metadata) = disk.migrate(&host).unwrap();
    assert_eq!(metadata.len(), bytes.len() as u64);
    let format: FormatErasureV3 = super::decode_format_erasure(&bytes).unwrap();
    assert_eq!(format.erasure.version, "3");
    assert_eq!(format.erasure.this, "one");
    assert_eq!(format.erasure.sets, [["one", "two"]]);
    assert_eq!(
        format.erasure.distribution_algo,
        FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1
    );
    assert!(!multipart.exists());
    let trash = disk.0.join(dirs.trash());
    let legacy = fs::read_dir(trash).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(legacy.join("upload")).unwrap(), b"old multipart data");
    assert_eq!(disk.migrate(&host).unwrap().0, bytes);
}

#[derive(Default)]
struct FailedRename {
    calls: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl EngineHost for FailedRename {
    fn rename_all(&self, source: &str, destination: &str, _: &str) -> Result<()> {
        self.calls.lock().unwrap().push((source.into(), destination.into()));
        Err(StorageError::FileAccessDenied.into())
    }
}

#[test]
fn a_v2_drive_without_old_uploads_and_one_with_a_rename_error_load_the_new_format() {
    let disk = FormatDirectory::new();
    disk.write(V2);
    let (bytes, _) = disk.migrate(&DefaultEngineHost).unwrap();
    let format: FormatErasureV3 = super::decode_format_erasure(&bytes).unwrap();
    assert_eq!(format.erasure.this, "two");
    assert_eq!(format.erasure.version, "3");

    let host = FailedRename::default();
    disk.write(V2);
    assert_eq!(disk.migrate(&host).unwrap().0, bytes);
    let calls = host.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, disk.0.join(host.sys_dirs().multipart()));
    assert!(calls[0].1.starts_with(disk.0.join(host.sys_dirs().trash())));
}

#[test]
fn refuses_unrecognized_format_headers_and_leaves_the_file_intact() {
    let disk = FormatDirectory::new();
    assert!(disk.migrate(&DefaultEngineHost).is_err());
    for (bytes, problem) in [
        (
            br#"{"version":"8","format":"xl"}"#.as_slice(),
            "format.Version expected",
        ),
        (br#"{"version":"1","format":"fs"}"#.as_slice(), "found backend type"),
        (
            br#"{"version":"1","format":"xl","xl":{"version":"9"}}"#.as_slice(),
            "unknown format version 9",
        ),
    ] {
        disk.write(bytes);
        let error = disk.migrate(&DefaultEngineHost).unwrap_err();
        assert!(error.to_string().contains(problem), "{error}");
        assert_eq!(fs::read(disk.format_path()).unwrap(), bytes);
    }
    assert!(
        format_erasure_migrate_v1_to_v2(V1, "2")
            .unwrap_err()
            .to_string()
            .contains("found 2")
    );
    assert!(format_erasure_migrate_v1_to_v2(b"broken", "1").is_err());
    assert!(format_get_backend_erasure_version(b"broken").is_err());
    assert!(format_get_backend_erasure_version(br#"{"version":"1","format":"xl","xl":"broken"}"#).is_err());

    let malformed_layout = br#"{"version":"1","format":"xl","xl":{"version":"2","sets":"broken"}}"#;
    disk.write(malformed_layout);
    let error = disk.migrate(&DefaultEngineHost).unwrap_err();
    assert!(error.to_string().contains("invalid type"));
    assert_eq!(fs::read(disk.format_path()).unwrap(), malformed_layout);
}

#[test]
fn rejects_unsupported_and_foreign_drive_layouts_during_startup() {
    let reference = new_format_erasure_v3(1, 2);
    let bytes = super::encode_format_erasure(&reference);
    assert_eq!(format_get_backend_erasure_version(&bytes).unwrap(), "3");
    let mut actual = reference.clone();
    actual.format_meta_v1.version = "9".into();
    assert!(
        check_format_erasure_value(&actual, None)
            .unwrap_err()
            .to_string()
            .contains("Unsupported version")
    );
    assert!(check_format_erasure_values(&[Some(actual)], &[None], 2).is_err());
    actual = reference.clone();
    actual.format_meta_v1.format = "fs".into();
    assert!(
        check_format_erasure_value(&actual, None)
            .unwrap_err()
            .to_string()
            .contains("Unsupported backend")
    );
    actual = reference.clone();
    actual.erasure.version = "1".into();
    assert!(
        check_format_erasure_value(&actual, None)
            .unwrap_err()
            .to_string()
            .contains("Unsupported Erasure")
    );
    actual = reference.clone();
    actual.erasure.sets.clear();
    assert!(
        check_format_erasure_values(&[Some(actual)], &[None], 2)
            .unwrap_err()
            .to_string()
            .contains("without erasure sets")
    );
    assert!(
        check_format_erasure_values(&[Some(reference.clone())], &[None], 2)
            .unwrap_err()
            .to_string()
            .contains("another erasure deployment")
    );
    assert!(
        check_format_erasure_values(&[None, Some(reference.clone())], &[None, None], 1)
            .unwrap_err()
            .to_string()
            .contains("already formatted")
    );

    assert!(
        format_erasure_v3_check(&reference, &new_format_erasure_v3(2, 2))
            .unwrap_err()
            .to_string()
            .contains("number of sets")
    );
    assert!(
        format_erasure_v3_check(&reference, &new_format_erasure_v3(1, 1))
            .unwrap_err()
            .to_string()
            .contains("same size")
    );
    assert!(
        format_erasure_v3_check(&reference, &new_format_erasure_v3(1, 2))
            .unwrap_err()
            .to_string()
            .contains("UUID on positions")
    );
    assert!(
        format_erasure_v3_check(&reference, &reference)
            .unwrap_err()
            .to_string()
            .contains("not found")
    );
    assert!(get_format_erasure_in_quorum(&[Some(reference), None, None, None]).is_err());
    assert!(get_format_erasure_in_quorum(&[None]).is_err());
    assert!(get_format_erasure_in_quorum(&[Some(FormatErasureV3::default())]).is_err());
}

#[test]
fn the_default_renamer_preserves_errors_other_than_missing_source() {
    let disk = FormatDirectory::new();
    let original = disk.0.join("original");
    let destination = disk.0.join("directory");
    fs::write(&original, b"file contents").unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("existing"), b"keep").unwrap();
    let error = DefaultEngineHost
        .rename_all(
            original.to_str().unwrap(),
            destination.to_str().unwrap(),
            disk.0.to_str().unwrap(),
        )
        .unwrap_err();
    let io_error = error.downcast_ref::<std::io::Error>().unwrap();
    assert_ne!(io_error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(fs::read(original).unwrap(), b"file contents");
    assert_eq!(fs::read(destination.join("existing")).unwrap(), b"keep");
}
