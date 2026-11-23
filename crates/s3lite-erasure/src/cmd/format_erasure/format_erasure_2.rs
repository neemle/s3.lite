use crate::internal::ioutil as xioutil;
use crate::env::{EngineHost, StorageOpts};
use crate::support::{boot_log_if, is_err};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::cmd::healing_tracker::init_healing_tracker;
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfo, DiskInfoOptions};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::domain::types::format_meta::{FORMAT_CONFIG_FILE, FORMAT_META_VERSION_V1, FormatMetaV1};
use s3lite_types::reloc::misc::must_get_uuid;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::erasure_metadata_utils::reduce_write_quorum_errs;
use s3lite_types::cmd::endpoint::Endpoints;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::domain::types::typed_errors::RequestError;
use std::collections::HashMap;
use crate::domain::kernel::units;
use crate::internal::{color, config, logger};
use crate::internal::config::storageclass;
use crate::cmd::format_erasure::format_erasure_v3::FormatErasureV3;
use crate::cmd::format_erasure::format_erasure::{new_format_erasure_v3, write_format_erasure};
use crate::cmd::format_erasure::format_layout::FormatLayout;

// Get backend Erasure format in quorum `format.json`.
pub fn get_format_erasure_in_quorum(formats: &[Option<FormatErasureV3>]) -> Result<FormatErasureV3> {
    // How many drives (in the formats) each format claims, the number of formats claiming it and the first of them.
    let mut format_count_map: HashMap<usize, (usize, &FormatErasureV3)> = HashMap::with_capacity(formats.len());
    for format in formats.iter().flatten() {
        format_count_map.entry(format.drives()).or_insert((0, format)).0 += 1;
    }

    let (drives, (count, format)) = format_count_map.into_iter().max_by_key(|(_, (count, _))| *count).ok_or(ErasureError::ReadQuorum)?;
    if drives == 0 || count < formats.len() / 2 {
        return Err(ErasureError::ReadQuorum.into());
    }

    let mut format = format.duplicate();
    format.erasure.this = String::new();
    Ok(format)
}

pub fn format_erasure_v3_check(reference: &FormatErasureV3, format: &FormatErasureV3) -> Result<()> {
    if reference.erasure.sets.len() != format.erasure.sets.len() {
        return Err(anyhow!("Expected number of sets {}, got {}", reference.erasure.sets.len(), format.erasure.sets.len()));
    }

    // Make sure that the sets match.
    for (i, (reference_set, set)) in reference.erasure.sets.iter().zip(&format.erasure.sets).enumerate() {
        if reference_set.len() != set.len() {
            return Err(anyhow!("Each set should be of same size, expected {} got {}", reference_set.len(), set.len()));
        }
        for (j, (reference_id, id)) in reference_set.iter().zip(set).enumerate() {
            if reference_id != id {
                return Err(anyhow!("UUID on positions {}:{} do not match with, expected {} got {}: ({})", i, j, reference_id, id, StorageError::InconsistentDisk));
            }
        }
    }

    // Make sure that the diskID is found in the set.
    if format.erasure.sets.iter().flatten().any(|id| *id == format.erasure.this) {
        return Ok(());
    }
    Err(anyhow!("DriveID {} not found in any drive sets {:?}", format.erasure.this, format.erasure.sets))
}

// saveFormatErasureAll - populates `format.json` on disks in its order.
async fn save_format_erasure_all(ctx: &Ctx, storage_disks: &[&Arc<dyn StorageAPI>], formats: &[FormatErasureV3], sys_dirs: &SysDirs) -> Result<()> {
    // Write `format.json` to all disks.
    let writes = storage_disks.iter().zip(formats).map(|(disk, format)| async move { write_format_erasure(disk, format, sys_dirs).await.err() });
    let mut errs = futures::future::join_all(writes).await;

    // Wait for the routines to finish.
    reduce_write_quorum_errs(ctx, &mut errs, &[], storage_disks.len() as i64).map_or(Ok(()), Err)
}

// relinquishes the underlying connection for all storage disks.
pub fn close_storage_disks(storage_disks: &[Option<Arc<dyn StorageAPI>>]) {
    let handles: Vec<_> = storage_disks
        .iter()
        .flatten()
        .map(|disk| {
            let disk = disk.clone();
            std::thread::spawn(move || {
                let _ = disk.close(); // Go ignores the returned error
            })
        })
        .collect();
    for handle in handles {
        let _ = handle.join(); // wg.Wait()
    }
}

// Initialize storage disks for each endpoint.
// Errors are returned for each endpoint with matching index.
pub async fn init_storage_disks_with_errors(endpoints: &Endpoints, options: StorageOpts, host: &dyn EngineHost) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<Option<Error>>) {
    // Bootstrap disks: each endpoint answers with its drive or its error.
    let opened = (0..endpoints.len()).map(|index| match host.new_storage_api(endpoints[index].clone(), options.clone()) {
        Ok(disk) => (Some(disk), None),
        Err(error) => (None, Some(error)),
    });
    opened.unzip()
}

// initFormatErasure - save Erasure format configuration on all disks.
pub async fn init_format_erasure(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], layout: &FormatLayout<'_>, sys_dirs: &SysDirs) -> Result<FormatErasureV3> {
    let FormatLayout { set_count, set_drive_count, deployment_id } = *layout;
    let disks = storage_disks.iter().map(|disk| disk.as_ref().ok_or_else(|| anyhow::Error::from(StorageError::DiskNotFound))).collect::<Result<Vec<_>>>()?;
    if set_drive_count == 0 || disks.len() != set_count * set_drive_count {
        return Err(RequestError::InvalidArgument.into());
    }
    let format = new_format_erasure_v3(set_count, set_drive_count);
    let want_at_most = ec_drives_no_config(set_drive_count)?;

    let mut formats: Vec<FormatErasureV3> = Vec::with_capacity(disks.len());
    for (set_index, set_disks) in disks.chunks(set_drive_count).enumerate() {
        for (drive_index, _) in set_disks.iter().enumerate() {
            let mut drive_format = format.duplicate();
            drive_format.erasure.this = format.erasure.sets[set_index][drive_index].clone();
            if !deployment_id.is_empty() {
                drive_format.format_meta_v1.id = deployment_id.to_string();
            }
            formats.push(drive_format);
        }
        let drives: Vec<(String, String)> = set_disks.iter().map(|disk| (disk.hostname(), disk.string())).collect();
        for line in host_warnings(set_index, want_at_most, &drives) {
            logger::info(&line, &[]);
        }
    }

    // Save formats `format.json` across all disks.
    save_format_erasure_all(ctx, &disks, &formats, sys_dirs).await?;

    get_format_erasure_in_quorum(&formats.into_iter().map(Some).collect::<Vec<_>>())
}

// The log lines about set `set_index` (hostname and description of each of its drives): a warning for every host that
// has more than `want_at_most` drives of the set, introduced by the list of the drives when more than one host serves it.
pub(super) fn host_warnings(set_index: usize, want_at_most: usize, drives: &[(String, String)]) -> Vec<String> {
    let mut host_count: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for (host, _) in drives {
        *host_count.entry(host).or_insert(0) += 1;
    }
    let crowded: Vec<&str> = host_count.iter().filter(|(_, count)| **count > want_at_most).map(|(host, _)| *host).collect();

    let mut lines = Vec::new();
    if !crowded.is_empty() && host_count.len() > 1 {
        lines.push(format!(" * Set {}:", set_index + 1));
        lines.extend(drives.iter().map(|(_, drive)| format!("   - Drive: {drive}")));
    }
    for host in crowded {
        let host = if host.is_empty() { "local" } else { host };
        lines.push(color::yellow("WARNING:") + &format!(" Host {host} has more than {want_at_most} drives of set. A host failure will result in data becoming unavailable."));
    }
    lines
}

// ecDrivesNoConfig returns the erasure coded drives in a set if no config has been set.
// It will attempt to read it from env variable and fall back to drives/2.
pub fn ec_drives_no_config(set_drive_count: usize) -> Result<usize> {
    let sc = storageclass::lookup_config(&config::KVS::default(), set_drive_count as i32)?;
    Ok(sc.get_parity_for_sc(storageclass::STANDARD) as usize)
}

// Initialize a new set of set formats which will be written to all disks.
pub fn new_heal_format_sets(ref_format: &FormatErasureV3, set_count: usize, set_drive_count: usize, formats: &[Option<FormatErasureV3>], errs: &[Option<Error>]) -> (Vec<Vec<Option<FormatErasureV3>>>, Vec<Vec<DiskInfo>>) {
    let mut new_formats: Vec<Vec<Option<FormatErasureV3>>> = vec![vec![]; set_count];
    let mut current_disks_info: Vec<Vec<DiskInfo>> = vec![vec![]; set_count];
    for i in 0..ref_format.erasure.sets.len() {
        new_formats[i] = vec![None; set_drive_count];
        current_disks_info[i] = vec![DiskInfo::default(); set_drive_count];
    }
    for i in 0..ref_format.erasure.sets.len() {
        for j in 0..ref_format.erasure.sets[i].len() {
            if let Some(error) = &errs[i * set_drive_count + j]
                && s3lite_errkit::has(error, &StorageError::UnformattedDisk) {
                    let mut nf = FormatErasureV3::default();
                    nf.format_meta_v1.id = ref_format.format_meta_v1.id.clone();
                    nf.format_meta_v1.format = ref_format.format_meta_v1.format.clone();
                    nf.format_meta_v1.version = ref_format.format_meta_v1.version.clone();
                    nf.erasure.this = ref_format.erasure.sets[i][j].clone();
                    nf.erasure.sets = ref_format.erasure.sets.clone();
                    nf.erasure.version = ref_format.erasure.version.clone();
                    nf.erasure.distribution_algo = ref_format.erasure.distribution_algo.clone();
                    new_formats[i][j] = Some(nf);
                }
            if let Some(format) = &formats[i * set_drive_count + j]
                && errs[i * set_drive_count + j].is_none()
                    && format.info.endpoint != "" {
                        current_disks_info[i][j] = format.info.clone();
                    }
        }
    }
    (new_formats, current_disks_info)
}
