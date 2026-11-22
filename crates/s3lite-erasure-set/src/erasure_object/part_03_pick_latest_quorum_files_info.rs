
use std::sync::Arc;
use s3lite_types::domain::types::ErasureError;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::FileInfoRequest;
use s3lite_erasure::cmd::OBJECT_OP_IGNORED_ERRS;
use s3lite_types::cmd::RawFileInfo;
use s3lite_service_core::cmd::Result;
use s3lite_types::cmd::StorageError;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::XlMetaV2;
use s3lite_types::cmd::XlMetaV2ShallowVersion;
use s3lite_erasure::cmd::count_errs;
use s3lite_service_core::cmd::is_err;
use s3lite_erasure::cmd::list_online_disks;
use s3lite_service_core::cmd::listing_read_quorum_error;
use s3lite_types::cmd::merge_xlv2_versions;
use s3lite_erasure::cmd::object_quorum_from_meta;
use s3lite_erasure::cmd::pick_valid_file_info;
use s3lite_service_core::cmd::read_all_raw_file_info;
use s3lite_erasure::cmd::reduce_read_quorum_errs;
// Parses the `xl.meta` of every disk; a disk whose `xl.meta` cannot be loaded gets its error recorded.
fn load_xl_metas(raw_file_infos: &[RawFileInfo], errs: &mut [Option<Error>]) -> Vec<Option<XlMetaV2>> {
    raw_file_infos
        .iter()
        .zip(errs.iter_mut())
        .map(|(raw_file_info, slot)| {
            let buffer = raw_file_info.buf.as_ref().filter(|buffer| !buffer.is_empty())?;
            let mut xl = XlMetaV2::default();
            match xl.load_or_convert(buffer) {
                Ok(_) => Some(xl),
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
fn fail_unanswered(errs: &mut Vec<Option<Error>>, metadata_array: &[Option<XlMetaV2>], error: Error, incl_free_versions: bool) {
    // No version in quorum proves absence only when every drive answered.
    let partial = s3lite_errkit::has(&error, &StorageError::FileNotFound) && !all_drives_answered(errs);
    let shared = s3lite_errkit::Shared::new(error);
    for (index, slot) in errs.iter_mut().enumerate().filter(|(_, slot)| slot.is_none()) {
        let failure = shared.error();
        let retryable = partial && has_version(metadata_array[index].as_ref(), incl_free_versions);
        *slot = Some(if retryable { anyhow::Error::new(ErasureError::ReadQuorum) } else { failure });
    }
}

// The id of the latest version that is in quorum; on failure the errors of the disks are recorded and None is returned.
fn latest_version_id(metadata_array: &[Option<XlMetaV2>], errs: &mut Vec<Option<Error>>, object: ObjectRef<'_>, incl_free_versions: bool) -> Option<String> {
    let shallow_versions: Vec<Vec<XlMetaV2ShallowVersion>> = metadata_array.iter().map(|xl| xl.as_ref().map(|xl| xl.versions.clone()).unwrap_or_default()).collect();
    let read_quorum = metadata_array.len().div_ceil(2);
    let metadata = XlMetaV2 { versions: merge_xlv2_versions(read_quorum, false, 1, &shallow_versions), ..Default::default() };
    match metadata.to_file_info_for(&FileInfoRequest { volume: object.bucket, path: object.object, version_id: "", incl_free_vers: incl_free_versions, all_parts: true }) {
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
fn version_file_info(xl: &XlMetaV2, object: ObjectRef<'_>, version_id: &str, read_data: bool, incl_free_versions: bool) -> Result<FileInfo> {
    // make sure to preserve this for diskmtime based healing bugfix.
    let mut file_info = xl.to_file_info_for(&FileInfoRequest { volume: object.bucket, path: object.object, version_id, incl_free_vers: incl_free_versions, all_parts: true })?;
    if read_data {
        file_info.data = xl.data.find(version_id).map(<[u8]>::to_vec);
    }
    Ok(file_info)
}

// NOTE(port): Go mutates the `errs` slice in place and returns it; here `errs` is `&mut` and only the FileInfo slice is returned.
pub fn pick_latest_quorum_files_info(raw_file_infos: &Vec<RawFileInfo>, errs: &mut Vec<Option<Error>>, object: ObjectRef<'_>, read_data: bool, incl_free_versions: bool) -> Vec<FileInfo> {
    let metadata_array = load_xl_metas(raw_file_infos, errs);
    let mut file_infos = vec![FileInfo::default(); raw_file_infos.len()];
    let Some(version_id) = latest_version_id(&metadata_array, errs, object, incl_free_versions) else {
        return file_infos;
    };
    for (index, xl) in metadata_array.iter().enumerate() {
        let Some(xl) = xl else {
            continue;
        };
        match version_file_info(xl, object, &version_id, read_data, incl_free_versions) {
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

// hasVersion reports whether a drive's xl.meta holds a version a read can
// return.
pub fn has_version(xl: Option<&XlMetaV2>, incl_free_versions: bool) -> bool {
    xl.is_some_and(|xl| xl.versions.iter().any(|version| incl_free_versions || !version.header.free_version()))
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
fn is_plain_not_found(error: &Option<Error>) -> bool {
    error.as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::FileNotFound) && error.to_string() == StorageError::FileNotFound.to_string())
}

impl ErasureObjects {
    // The read quorum of the object, when the errors of the disks allow a read at all.
    fn listing_read_quorum(&self, metadata: &Vec<FileInfo>, errs: &mut Vec<Option<Error>>) -> Option<i64> {
        let (quorum, _) = object_quorum_from_meta(&GLOBAL_CONTEXT, metadata, errs, self.default_parity_count as i64).ok()?;
        reduce_read_quorum_errs(&GLOBAL_CONTEXT, errs, &g14_ignored_targets(), quorum).is_none().then_some(quorum)
    }

    // readListingFileInfo is the read-only, latest-version metadata path for listing
    // recovery. Ordinary GET keeps its fast-read, healing and dangling semantics.
    // Absence is proved before decoding can replace a native storage error: every
    // configured slot must have returned FileNotFound in this read.
    pub async fn read_listing_file_info(&self, bucket: &str, object: &str) -> Result<(FileInfo, bool)> {
        let quorum_error = || listing_read_quorum_error(bucket, object);
        let disks = self.get_disks();
        if disks.is_empty() || disks.len() != self.set_drive_count {
            return Err(quorum_error());
        }
        // An offline slot is not evidence of absence, even if a test or transport
        // implementation could return a cached not-found response for it.
        let online: Vec<Option<Arc<dyn StorageAPI>>> = disks.iter().map(|disk| disk.clone().filter(|disk| disk.is_online())).collect();
        let (raw, mut errs) = read_all_raw_file_info(&online, bucket, object, false).await;
        // TODO(port): ctx.Err() check dropped (no context)
        if errs.iter().all(is_plain_not_found) {
            return Ok((FileInfo::default(), true));
        }

        // Keep the same latest-version and actual object parity quorum as GET,
        // without its opportunistic dangling deletion or generic NotFound mapping.
        let metadata = pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new(bucket, object), false, false);
        let quorum = self.listing_read_quorum(&metadata, &mut errs).ok_or_else(quorum_error)?;
        let (_, mod_time, etag) = list_online_disks(&disks, &metadata, &errs, quorum);
        let file_info = pick_valid_file_info(&GLOBAL_CONTEXT, &metadata, mod_time, &etag, quorum).map_err(|_| quorum_error())?;
        if !file_info.deleted && file_info.erasure.distribution.len() != disks.len() {
            return Err(quorum_error());
        }
        Ok((file_info, false))
    }
}

