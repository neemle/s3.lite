use crate::prelude::*;
use crate::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use crate::pkg::sync::errgroup;
use crate::erasure_multipart::parts_quorum::PartsQuorum;

// Port notes: `ctx context.Context` params are dropped (PORTING.md). Sentinel errors are called as `errFoo()`;
// `errors.Is(a, b)` -> `s3lite_errkit::has(&a, &b)`; variadic `pathJoin(a, b)` -> `pathJoin(&[a, b])`; variadic
// `toObjectErr(err, a, b)` -> `toObjectErr(err, &[a, b])`; `time.Time` -> chrono s3lite_time::Timestamp (zero value
// == s3lite_time::Timestamp::default()).
pub fn time_since(timestamp: &Timestamp) -> Duration {
    (Timestamp::now() - *timestamp).to_std().unwrap_or_default()
}

// extractModTimeFromUploadIDDir extracts creation time from the upload ID directory on disk.
// On-disk directory names are of the form <UUID>x<UnixNano>.
// Parse the native format first: plaintext UUIDs can also be valid Base64.
// Preserve the previous encoded-format parser for compatibility.
pub fn extract_mod_time_from_upload_id_dir(upload_id_dir: &str) -> Timestamp {
    if let Some(mod_time) = multipart_upload_time(upload_id_dir) {
        return mod_time;
    }
    if let Ok(b64) = RawURLEncoding.decode(upload_id_dir) {
        let text = String::from_utf8_lossy(&b64).to_string();
        let split: Vec<&str> = text.split('x').collect();
        if split.len() == 2
            && let Ok(nanos) = split[1].parse::<i64>() {
                return Timestamp(Utc.timestamp_nanos(nanos));
            }
    }
    Timestamp::default()
}

// readDirNames lists the entries of dirPath.
pub(super) fn read_dir_names(host: &dyn XlStorageHost, dir_path: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let _ = read_dir_fn(host, dir_path, |name: String, _typ: FileMode| -> Result<()> {
        names.push(name);
        Ok(())
    });
    names
}

pub fn multipart_upload_info(deployment_id: &str, bucket: &str, object: &str, upload_uuid: &str, fallback: Timestamp) -> MultipartInfo {
    let mut initiated = fallback;
    if let Some(parsed) = multipart_upload_time(upload_uuid) {
        initiated = parsed;
    }
    MultipartInfo {
        bucket: bucket.to_string(),
        object: object.to_string(),
        upload_id: RawURLEncoding.encode(format!("{}.{}", deployment_id, upload_uuid).as_bytes()),
        initiated: initiated,
        ..Default::default()
    }
}

/// `fmt.Sscanf(name, "part.%d", &number)`: the "part." prefix and a leading integer.
pub(super) fn scan_part_number(name: &str) -> Option<i32> {
    let rest = name.strip_prefix("part.")?;
    let digits_end = rest
        .char_indices()
        .take_while(|(index, ch)| ch.is_ascii_digit() | ((*index == 0) & ((*ch == '+') | (*ch == '-'))))
        .last()
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    rest[..digits_end].parse::<i32>().ok()
}

/// The listing info of a stored part.
pub fn part_info_of(part: &ObjectPartInfo) -> PartInfo {
    let checksum_of = |algorithm: &str| part.checksums.as_ref().and_then(|checksums| checksums.get(algorithm)).cloned().unwrap_or_default();
    PartInfo {
        part_number: part.number as i32,
        last_modified: part.mod_time,
        e_tag: part.e_tag.clone(),
        size: part.size,
        actual_size: part.actual_size,
        checksum_crc32: checksum_of("CRC32"),
        checksum_crc32_c: checksum_of("CRC32C"),
        checksum_sha1: checksum_of("SHA1"),
        checksum_sha256: checksum_of("SHA256"),
        checksum_crc64_nvme: checksum_of("CRC64NVME"),
        ..Default::default()
    }
}

pub async fn read_parts(disks: &[Option<Arc<dyn StorageAPI>>], bucket: &str, part_meta_paths: &[String], part_numbers: &[i32], read_quorum: isize) -> Result<Vec<ObjectPartInfo>> {
    let (parts, _) = read_parts_with_reports(disks, bucket, part_meta_paths, part_numbers, read_quorum).await?;
    Ok(parts)
}

/// The parts in quorum, and what each drive reported about them, in the order of the drives.
pub(super) async fn read_parts_with_reports(disks: &[Option<Arc<dyn StorageAPI>>], bucket: &str, part_meta_paths: &[String], part_numbers: &[i32], read_quorum: isize) -> Result<(Vec<ObjectPartInfo>, Vec<Vec<Option<ObjectPartInfo>>>)> {
    let reported = read_parts_from_disks(disks, bucket, part_meta_paths, read_quorum).await?;
    let quorum = PartsQuorum { reported, part_meta_paths, part_numbers, read_quorum };
    let parts = (0..part_meta_paths.len()).map(|index| quorum.part_in_quorum(index)).collect();
    Ok((parts, quorum.reported))
}

/// What each drive reports about the parts; a drive that answered a different number of parts has an empty list.
async fn read_parts_from_disks(disks: &[Option<Arc<dyn StorageAPI>>], bucket: &str, part_meta_paths: &[String], read_quorum: isize) -> Result<Vec<Vec<Option<ObjectPartInfo>>>> {
    let group = errgroup::with_n_errs(disks.len());

    let reported: Arc<Mutex<Vec<Vec<Option<ObjectPartInfo>>>>> = Arc::new(Mutex::new(vec![Vec::new(); disks.len()]));
    // Rename file on all underlying storage disks.
    for (index, disk) in disks.iter().enumerate() {
        let disk = disk.clone();
        let reported = reported.clone();
        let bucket = bucket.to_string();
        let part_meta_paths = part_meta_paths.to_vec();
        group.spawn(
            async move {
                let Some(disk) = disk else {
                    return Err(anyhow::Error::new(StorageError::DiskNotFound));
                };
                let parts = disk.read_parts(&GLOBAL_CONTEXT, bucket, part_meta_paths).await?;
                reported.lock().unwrap()[index] = parts.into_iter().map(|part| part.map(|boxed| *boxed)).collect();
                Ok(())
            },
            index,
        );
    }

    if let Some(err) = reduce_read_quorum_errs(&GLOBAL_CONTEXT, &mut group.wait().await, &OBJECT_OP_IGNORED_ERRS, read_quorum as i64) {
        return Err(err);
    }
    let reported = reported.lock().unwrap().clone();
    Ok(reported)
}

pub fn obj_part_to_part_err(part: &ObjectPartInfo) -> Error {
    if part.error.contains("file not found") {
        return InvalidPart { part_number: part.number as i32, ..Default::default() }.into();
    }
    if part.error.contains("Specified part could not be found") {
        return InvalidPart { part_number: part.number as i32, ..Default::default() }.into();
    }
    if part.error.contains(&anyhow::Error::new(ErasureError::ReadQuorum).to_string()) {
        return anyhow::Error::new(ErasureError::ReadQuorum);
    }
    anyhow!("{}", part.error)
}
