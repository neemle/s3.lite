use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use crate::prelude::Mutex;
use s3lite_ctx::Ctx;
use futures::FutureExt;
use crate::internal::logger;
use crate::pkg::sync::errgroup;
use crate::erasure_object::object_info_get_fn::ObjectInfoGetFn;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MergeRule, VersionEntry};
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::{container_of, drive_format, load_failure};

// The object info reader of an erasure set as a func value.
pub fn er_get_object_info_fn(erasure_objects: &ErasureObjects) -> ObjectInfoGetFn {
    let erasure_objects = erasure_objects.clone();
    Arc::new(move |_ctx: Ctx, bucket: String, object: String, options: ObjectOptions| {
        let erasure_objects = erasure_objects.clone();
        async move { erasure_objects.read_object_info(&bucket, &object, &options).await }.boxed()
    })
}

// Object Operations

pub fn count_online_disks(online_disks: &Vec<Option<Arc<dyn StorageAPI>>>) -> usize {
    online_disks.iter().flatten().filter(|disk| disk.is_online()).count()
}

// The error of a read that found nothing: the version is what is missing when one was asked for.
pub fn missing_version_error(version_id: &str) -> Error {
    if version_id.is_empty() {
        anyhow::Error::new(StorageError::FileNotFound)
    } else {
        anyhow::Error::new(StorageError::FileVersionNotFound)
    }
}

// The error of a read that hit a delete marker: not found, or method not allowed when the marker was addressed by version.
pub fn delete_marker_error(bucket: &str, object: &str, not_found: bool) -> Error {
    let cause = if not_found {
        anyhow::Error::new(StorageError::FileNotFound)
    } else {
        anyhow::Error::new(RequestError::MethodNotAllowed)
    };
    to_object_err(cause, &[bucket, object])
}

// Whether the object data travels inside xl.meta, so that it is already in memory once the metadata is read.
pub fn holds_inline_data(file_info: &FileInfo) -> bool {
    file_info.inline_data() || file_info.data.as_ref().map_or(0, std::vec::Vec::len) > 0
}

pub fn audit_dangling_object_deletion(runtime: HostPorts<'_>, bucket: &str, object: &str, version_id: &str, tags: &HashMap<String, String>) {
    if logger::audit_targets().is_empty() {
        return;
    }

    let options = AuditLogOptions {
        event: "DeleteDanglingObject".to_string(),
        bucket: bucket.to_string(),
        object: object.to_string(),
        version_id: version_id.to_string(),
        tags: tags.clone(),
        ..Default::default()
    };

    audit_log_internal(runtime, &GLOBAL_CONTEXT, options);
}

pub fn join_errs(errs: &Vec<Option<Error>>) -> String {
    let texts: Vec<String> = errs.iter().map(|error| error.as_ref().map_or_else(|| "<nil>".to_string(), ToString::to_string)).collect();
    texts.join(",")
}

pub fn file_info_from_raw(raw_file_info: &RawFileInfo, bucket: &str, object: &str, read_data: bool, incl_free_versions: bool) -> Result<FileInfo> {
    let request = FileInfoRequest { volume: bucket, path: object, version_id: "", incl_free_vers: incl_free_versions, all_parts: true };
    drive_format(XlMetaSettings::default()).file_info(raw_file_info.buf.as_deref().unwrap_or(&[]), &request, read_data)
}

// Reads the raw xl.meta of an object from one disk.
async fn read_raw_file_info(disk: Option<Arc<dyn StorageAPI>>, bucket: String, object: String, read_data: bool) -> Result<RawFileInfo> {
    let disk = disk.ok_or_else(|| anyhow::Error::new(StorageError::DiskNotFound))?;
    disk.read_xl(&GLOBAL_CONTEXT, bucket, object, read_data).await
}

pub async fn read_all_raw_file_info(disks: &Vec<Option<Arc<dyn StorageAPI>>>, bucket: &str, object: &str, read_data: bool) -> (Vec<RawFileInfo>, Vec<Option<Error>>) {
    let raw_file_infos: Arc<Mutex<Vec<RawFileInfo>>> = Arc::new(Mutex::new(vec![RawFileInfo::default(); disks.len()]));
    let group = errgroup::with_n_errs(disks.len());
    for (index, disk) in disks.iter().enumerate() {
        let raw_file_infos = raw_file_infos.clone();
        let (disk, bucket, object) = (disk.clone(), bucket.to_string(), object.to_string());
        group.spawn(async move {
            raw_file_infos.lock().unwrap()[index] = read_raw_file_info(disk, bucket, object, read_data).await?;
            Ok::<(), Error>(())
        }, index);
    }

    let errs = group.wait().await;
    let raw_file_infos = raw_file_infos.lock().unwrap().clone();
    (raw_file_infos, errs)
}

// Parses the `xl.meta` of every disk; a disk whose `xl.meta` cannot be loaded gets its error recorded.
fn load_xl_metas(raw_file_infos: &[RawFileInfo], errs: &mut [Option<Error>]) -> Vec<Option<Vec<VersionEntry>>> {
    let format = drive_format(XlMetaSettings::default());
    raw_file_infos
        .iter()
        .zip(errs.iter_mut())
        .map(|(raw_file_info, slot)| {
            let buffer = raw_file_info.buf.as_ref().filter(|buffer| !buffer.is_empty())?;
            let loaded = container_of(buffer).and_then(|record| format.decode(&record).map_err(load_failure));
            match loaded {
                Ok(journal) => Some(journal.versions),
                Err(error) => {
                    *slot = Some(error);
                    None
                }
            }
        })
        .collect()
}

// Records the error of a lookup on every disk that has no error yet. A drive that holds a version
// keeps a missing latest version retryable, unless every drive answered.
fn fail_unanswered(errs: &mut Vec<Option<Error>>, metadata_array: &[Option<Vec<VersionEntry>>], error: Error, incl_free_versions: bool) {
    // No version in quorum proves absence only when every drive answered.
    let partial = s3lite_errkit::has(&error, &StorageError::FileNotFound) && !all_drives_answered(errs);
    let shared = s3lite_errkit::Shared::new(error);
    for (index, slot) in errs.iter_mut().enumerate().filter(|(_, slot)| slot.is_none()) {
        let failure = shared.error();
        let retryable = partial && has_version(metadata_array[index].as_deref(), incl_free_versions);
        *slot = Some(if retryable { anyhow::Error::new(ErasureError::ReadQuorum) } else { failure });
    }
}

// The id of the latest version that is in quorum; on failure the errors of the disks are recorded and None is returned.
fn latest_version_id(metadata_array: &[Option<Vec<VersionEntry>>], errs: &mut Vec<Option<Error>>, object: ObjectRef<'_>, incl_free_versions: bool) -> Option<String> {
    let versions: Vec<&[VersionEntry]> = metadata_array.iter().map(|held| held.as_deref().unwrap_or_default()).collect();
    let read_quorum = metadata_array.len().div_ceil(2);
    let format = drive_format(XlMetaSettings::default());
    let merged = format.merge(&versions, MergeRule { quorum: read_quorum, strict: false, wanted: 1 });
    let request = FileInfoRequest { volume: object.bucket, path: object.object, version_id: "", incl_free_vers: incl_free_versions, all_parts: true };
    // A record without versions answers a read with an empty entry; the server's list of versions says nothing was found.
    let record = format.encode(&Journal { versions: merged.clone(), ..Default::default() }).map_err(load_failure);
    let latest: Result<FileInfo> = if merged.is_empty() { Err(StorageError::FileNotFound.into()) } else { record.and_then(|record| format.file_info(&record, &request, false)) };
    match latest {
        Ok(latest) if latest.is_valid() => Some(if latest.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { latest.version_id }),
        Ok(_) => {
            for slot in errs.iter_mut().filter(|slot| slot.is_none()) {
                *slot = Some(anyhow::Error::new(StorageError::FileCorrupt));
            }
            None
        }
        Err(error) => {
            fail_unanswered(errs, metadata_array, error, incl_free_versions);
            None
        }
    }
}

// The file info of one disk for the given version.
fn version_file_info(raw_file_info: &RawFileInfo, object: ObjectRef<'_>, version_id: &str, read_data: bool, incl_free_versions: bool) -> Result<FileInfo> {
    // make sure to preserve this for diskmtime based healing bugfix.
    let request = FileInfoRequest { volume: object.bucket, path: object.object, version_id, incl_free_vers: incl_free_versions, all_parts: true };
    let record = container_of(raw_file_info.buf.as_deref().unwrap_or_default())?;
    drive_format(XlMetaSettings::default()).file_info(&record, &request, read_data)
}

// NOTE(port): the reference mutates the `errs` slice in place and returns it; here `errs` is `&mut` and only the FileInfo slice
// is returned.
pub fn pick_latest_quorum_files_info(raw_file_infos: &Vec<RawFileInfo>, errs: &mut Vec<Option<Error>>, object: ObjectRef<'_>, read_data: bool, incl_free_versions: bool) -> Vec<FileInfo> {
    let metadata_array = load_xl_metas(raw_file_infos, errs);
    let mut file_infos = vec![FileInfo::default(); raw_file_infos.len()];
    let Some(version_id) = latest_version_id(&metadata_array, errs, object, incl_free_versions) else {
        return file_infos;
    };
    for (index, loaded) in metadata_array.iter().enumerate() {
        let Some(versions) = loaded else {
            continue;
        };
        // A drive whose record holds no version does not hold the one asked for.
        let found = if versions.is_empty() { Err(anyhow::Error::from(StorageError::FileVersionNotFound)) } else { version_file_info(&raw_file_infos[index], object, &version_id, read_data, incl_free_versions) };
        match found {
            Ok(file_info) => {
                file_infos[index] = file_info;
                errs[index] = None;
            }
            Err(error) => errs[index] = Some(error),
        }
    }
    // Return all the metadata.
    file_infos
}
// g14_ignoredTargets views objectOpIgnoredErrs as `&dyn ErrMatch` entries.
pub fn g14_ignored_targets() -> Vec<&'static dyn s3lite_errkit::ErrMatch> {
    OBJECT_OP_IGNORED_ERRS.to_vec()
}

// allDrivesAnswered reports whether every drive returned its metadata or a
// definitive answer that it has none. Offline drives keep StorageError::DiskOngoingReq
// in getObjectFileInfo; unreachable ones return StorageError::DiskNotFound or a
// transport error.
pub fn all_drives_answered(errs: &Vec<Option<Error>>) -> bool {
    let definitive: [&dyn s3lite_errkit::ErrMatch; 4] = [&StorageError::FileNotFound, &StorageError::FileVersionNotFound, &StorageError::FileCorrupt, &StorageError::VolumeNotFound];
    errs.iter().flatten().all(|error| is_err(error, &definitive))
}

pub(super) fn object_metadata_quorums(
    metadata: &[FileInfo],
    errs: &mut [Option<Error>],
    default_parity: i64,
) -> Result<(i64, i64)> {
    let result = object_quorum_from_meta(&GLOBAL_CONTEXT, metadata, errs, default_parity);
    // A miss on some drives cannot override the retryable result assigned by
    // the latest-version selection to a drive that still holds a version.
    if result.as_ref().is_err_and(is_err_object_not_found)
        && errs.iter().flatten().any(|err| s3lite_errkit::has(err, &ErasureError::ReadQuorum))
    {
        return Err(ErasureError::ReadQuorum.into());
    }
    result
}

// hasVersion reports whether a drive's xl.meta holds a version a read can
// return.
pub fn has_version(versions: Option<&[VersionEntry]>, incl_free_versions: bool) -> bool {
    versions.is_some_and(|versions| versions.iter().any(|version| incl_free_versions || !version.flags.free_version))
}

// Checking if an object is dangling costs some IOPS; hence implementing this function
// which decides which condition it is useful to check if an object is dangling
//
//	  errs: errors from reading xl.meta in all disks
//	   err: reduced errs
//	bucket: the object name in question
pub fn should_check_for_dangling(err: &Error, errs: &Vec<Option<Error>>, bucket: &str, sys_dirs: &SysDirs) -> bool {
    // Avoid data in the system volume for now
    if bucket == sys_dirs.meta() {
        return false;
    }
    // Check if we have a read quorum issue
    if s3lite_errkit::has(err, &ErasureError::ReadQuorum) {
        return true;
    }
    // Check if the object is non-existent on most disks but not all of them
    let not_found = s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::FileVersionNotFound);
    not_found && count_errs(errs, None) > 0
}

pub async fn read_all_xl(disks: &Vec<Option<Arc<dyn StorageAPI>>>, bucket: &str, object: &str, read_data: bool, incl_free_versions: bool) -> (Vec<FileInfo>, Vec<Option<Error>>) {
    let (raw_file_infos, mut errs) = read_all_raw_file_info(disks, bucket, object, read_data).await;
    let meta_arr = pick_latest_quorum_files_info(&raw_file_infos, &mut errs, ObjectRef::new(bucket, object), read_data, incl_free_versions);
    (meta_arr, errs)
}

// Whether the error is the plain not-found answer of a drive, with no other cause attached.
pub(super) fn is_plain_not_found(error: &Option<Error>) -> bool {
    error.as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::FileNotFound) && error.to_string() == StorageError::FileNotFound.to_string())
}

pub fn listing_read_quorum_error(bucket: &str, object: &str) -> Error {
    InsufficientReadQuorum { bucket: bucket.to_string(), object: decode_dir_object(object), err: Some(anyhow::Error::new(ErasureError::ReadQuorum).into()), type_: RQ_INCONSISTENT_META }.into()
}

// Renames the data of one object on one disk; returns the version signature and the previous data dir.
pub(super) async fn rename_on_disk(disk: Option<Arc<dyn StorageAPI>>, rename: RenameMove, mut file_info: FileInfo, index: usize) -> Result<(Vec<u8>, String)> {
    let disk = disk.ok_or_else(|| anyhow::Error::new(StorageError::DiskNotFound))?;
    // Pick one FileInfo for a disk at index.
    // Assign index when index is initialized
    if file_info.erasure.index == 0 {
        file_info.erasure.index = index + 1;
    }
    if !file_info.is_valid() {
        return Err(anyhow::Error::new(StorageError::FileCorrupt));
    }
    let response = disk.rename_data(&GLOBAL_CONTEXT, rename, file_info, RenameOptions::default()).await?;
    Ok((response.sign, response.old_data_dir))
}
