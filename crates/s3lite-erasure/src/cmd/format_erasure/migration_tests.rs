use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE;
use s3lite_types::reloc::misc::must_get_uuid;

use super::{FormatErasureV3, format_erasure_migrate};
use crate::env::EngineHost;
use crate::prelude::Result;

struct FormatFile {
    directory: PathBuf,
    metadata: PathBuf,
    path: PathBuf,
}

impl FormatFile {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("s3lite-erasure-{}", must_get_uuid()));
        let metadata = directory.join(SysDirs::standard().meta());
        fs::create_dir(&directory).unwrap();
        fs::create_dir(&metadata).unwrap();
        let path = metadata.join(FORMAT_CONFIG_FILE);
        Self {
            directory,
            metadata,
            path,
        }
    }

    fn export(&self) -> &str {
        self.directory.to_str().unwrap()
    }
}

impl Drop for FormatFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.metadata);
        let _ = fs::remove_dir(&self.directory);
    }
}

#[derive(Default)]
struct RenameHost {
    calls: Mutex<Vec<(PathBuf, PathBuf)>>,
    error: Option<StorageError>,
}

impl EngineHost for RenameHost {
    fn rename_all(&self, source: &str, destination: &str, _: &str) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push((PathBuf::from(source), PathBuf::from(destination)));
        self.error.map_or(Ok(()), |error| Err(error.into()))
    }
}

#[test]
fn legacy_drive_format_is_rewritten_with_the_same_members_and_distribution() {
    let file = FormatFile::new();
    let host = RenameHost::default();
    let current = [
        r#"{"version":"1","format":"xl","xl":{"version":"1","drive":"disk-1","jbod":["disk-1","disk-2"]}}"#,
        r#"{"version":"1","format":"xl","xl":{"version":"2","this":"disk-1","sets":[["disk-1","disk-2"]],"distributionAlgo":"CRCMOD"}}"#,
    ];
    for document in current {
        fs::write(&file.path, document).unwrap();
        let (bytes, info) = format_erasure_migrate(file.export(), &host).unwrap();
        let migrated: FormatErasureV3 = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(migrated.erasure.version, "3");
        assert_eq!(migrated.erasure.this, "disk-1");
        assert_eq!(migrated.erasure.sets, [["disk-1", "disk-2"]]);
        assert_eq!(migrated.erasure.distribution_algo, "CRCMOD");
        assert_eq!(info.len(), bytes.len() as u64);
        assert_eq!(fs::read(&file.path).unwrap(), bytes);
        assert_eq!(format_erasure_migrate(file.export(), &host).unwrap().0, bytes);
    }
    let moves = host.calls.lock().unwrap();
    assert_eq!(
        moves.len(),
        2,
        "current-format reads must leave the multipart layout alone"
    );
    let dirs = host.sys_dirs();
    for (source, destination) in moves.iter() {
        assert_eq!(source, &file.directory.join(dirs.multipart()));
        assert_eq!(destination.parent().unwrap(), file.directory.join(dirs.trash()));
    }
}

#[test]
fn a_legacy_multipart_rename_failure_does_not_prevent_format_migration() {
    let file = FormatFile::new();
    let original = r#"{"version":"1","format":"xl","xl":{"version":"2","this":"disk-1","sets":[["disk-1"]],"distributionAlgo":"CRCMOD"}}"#;
    for fault in [StorageError::FileNotFound, StorageError::FaultyDisk] {
        fs::write(&file.path, original).unwrap();
        let host = RenameHost {
            error: Some(fault),
            ..Default::default()
        };
        let (bytes, _) = format_erasure_migrate(file.export(), &host).unwrap();
        let migrated: FormatErasureV3 = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(migrated.erasure.version, "3");
        assert_eq!(migrated.erasure.this, "disk-1");
        assert_eq!(host.calls.lock().unwrap().len(), 1);
    }
}

#[test]
fn failed_migration_leaves_unrecognized_formats_on_disk() {
    let file = FormatFile::new();
    let host = RenameHost::default();
    assert!(format_erasure_migrate(file.export(), &host).is_err());
    for (document, detail) in [
        ("{", "Drive "),
        (
            r#"{"version":"1","format":"xl","xl":{"version":"9"}}"#,
            "unknown format version",
        ),
        (
            r#"{"version":"1","format":"xl","xl":{"version":"2","sets":true}}"#,
            "Drive ",
        ),
    ] {
        fs::write(&file.path, document).unwrap();
        let error = format_erasure_migrate(file.export(), &host).unwrap_err();
        assert!(error.to_string().contains(detail), "{error:#}");
        assert!(error.to_string().contains(file.export()), "{error:#}");
        assert_eq!(fs::read_to_string(&file.path).unwrap(), document);
    }
    assert!(host.calls.lock().unwrap().is_empty());
}
