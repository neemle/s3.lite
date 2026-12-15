//! Volume names and paths no drive accepts: every operation refuses them and leaves the drive as it was.
use crate::fixture::{BUCKET, Drive, FIRST, FaultyHost, committed, ctx, version};
use crate::ops::observe;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::CHECK_PART_SUCCESS;
use s3lite_types::cmd::storage_errors::StorageError;

/// Every writing operation that stays in place on the given volume and path: the names of those that did not fail.
async fn accepted_writes(drive: &Drive, volume: &str, path: &str) -> Vec<&'static str> {
    let api = drive.api();
    let at = || StoragePath::new(volume, path);
    let info = || version("obj", FIRST, 100);
    let owned = || (volume.to_string(), path.to_string());
    let mut reader = &b"data"[..];
    let source = FileSource { size: 4, reader: &mut reader };
    let delete_options = DeleteVersionOpts { force_del_marker: false, opts: Default::default() };
    let outcomes = [
        ("create_file", api.create_file(&ctx(), String::new(), at(), source).await.is_ok()),
        ("write_all", api.write_all(&ctx(), owned().0, owned().1, b"data".to_vec()).await.is_ok()),
        ("append_file", api.append_file(&ctx(), owned().0, owned().1, b"data".to_vec()).await.is_ok()),
        ("write_metadata", api.write_metadata(&ctx(), String::new(), at(), info()).await.is_ok()),
        ("update_metadata", api.update_metadata(&ctx(), at(), info(), Default::default()).await.is_ok()),
        ("delete_version", api.delete_version(&ctx(), at(), info(), delete_options).await.is_ok()),
    ];
    outcomes.into_iter().filter(|(_, ok)| *ok).map(|(name, _)| name).collect()
}

/// Every rename from or to the given volume and path: the names of those that did not fail.
async fn accepted_renames(drive: &Drive, volume: &str, path: &str) -> Vec<&'static str> {
    let api = drive.api();
    let at = || StoragePath::new(volume, path);
    let good = || StoragePath::new(BUCKET, "notes");
    let info = || version("obj", FIRST, 100);
    let outcomes = [
        ("rename_file from", api.rename_file(&ctx(), RenameMove { src: at(), dst: good() }).await.is_ok()),
        ("rename_file to", api.rename_file(&ctx(), RenameMove { src: good(), dst: at() }).await.is_ok()),
        ("rename_data from", api.rename_data(&ctx(), RenameMove { src: at(), dst: good() }, info(), Default::default()).await.is_ok()),
        ("rename_data to", api.rename_data(&ctx(), RenameMove { src: good(), dst: at() }, info(), Default::default()).await.is_ok()),
        ("rename_part", api.rename_part(&ctx(), RenameMove { src: good(), dst: at() }, Vec::new(), String::new()).await.is_ok()),
    ];
    outcomes.into_iter().filter(|(_, ok)| *ok).map(|(name, _)| name).collect()
}

/// Every reading operation on the given volume and path: the names of those that did not fail.
async fn accepted_reads(drive: &Drive, volume: &str, path: &str) -> Vec<&'static str> {
    let api = drive.api();
    let at = || StoragePath::new(volume, path);
    let info = || version("obj", FIRST, 100);
    let owned = || (volume.to_string(), path.to_string());
    let location = VersionLoc { origvolume: String::new(), path: at(), version_id: String::new() };
    let mut bytes = [0u8; 2];
    let slice = FileSlice { offset: 0, buf: &mut bytes };
    let outcomes = [
        ("read_version", api.read_version(&ctx(), location, Default::default()).await.is_ok()),
        ("read_xl", api.read_xl(&ctx(), owned().0, owned().1, false).await.is_ok()),
        ("read_all", api.read_all(&ctx(), owned().0, owned().1).await.is_ok()),
        ("read_file", api.read_file(&ctx(), at(), slice, None).await.is_ok()),
        ("read_file_stream", api.read_file_stream(&ctx(), at(), 0, 1).await.is_ok()),
        ("check_parts", api.check_parts(&ctx(), owned().0, owned().1, info()).await.is_ok()),
        ("verify_file", api.verify_file(&ctx(), owned().0, owned().1, info()).await.is_ok_and(|found| found.results.contains(&CHECK_PART_SUCCESS))),
    ];
    outcomes.into_iter().filter(|(_, ok)| *ok).map(|(name, _)| name).collect()
}

/// The operations that accept a volume and a path, described; nothing when every operation refuses them.
async fn taken(drive: &Drive, volume: &str, path: &str) -> Option<String> {
    let mut names = accepted_writes(drive, volume, path).await;
    names.extend(accepted_renames(drive, volume, path).await);
    names.extend(accepted_reads(drive, volume, path).await);
    let described = || format!("volume of {} and path of {} characters ({volume:.8}): {names:?}", volume.len(), path.len());
    (!names.is_empty()).then(described)
}

#[tokio::test]
async fn names_no_drive_holds_are_refused_by_every_operation() {
    let drive = committed(FaultyHost::new(false)).await;
    let before = observe(&drive).await;
    let long = "n".repeat(256);
    let mut accepted = Vec::new();
    for (volume, path) in [("", "notes"), (".", "notes"), ("..", "notes"), (long.as_str(), "notes"), (BUCKET, long.as_str())] {
        accepted.extend(taken(&drive, volume, path).await);
    }
    assert_eq!(accepted, Vec::<String>::new());
    assert_eq!(observe(&drive).await, before, "nothing was written, moved or removed");
}

#[tokio::test]
async fn a_volume_that_cannot_be_checked_refuses_the_operations_that_need_it() {
    let drive = committed(FaultyHost::new(false)).await;
    for origvolume in ["", ".."] {
        let listed = drive.api().list_dir(&ctx(), origvolume.to_string(), StoragePath::new(BUCKET, ""), -1).await;
        assert_eq!(listed.is_ok(), origvolume.is_empty(), "{origvolume:?}");
    }
    let location = VersionLoc { origvolume: "no-such-bucket".to_string(), path: StoragePath::new(BUCKET, "obj"), version_id: String::new() };
    let error = drive.api().read_version(&ctx(), location, Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound), "{error:#}");
}
