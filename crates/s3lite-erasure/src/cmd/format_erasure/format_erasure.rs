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
use crate::cmd::format_erasure::constants::{FORMAT_BACKEND_ERASURE, FORMAT_BACKEND_ERASURE_SINGLE, FORMAT_ERASURE_VERSION_V1, FORMAT_ERASURE_VERSION_V2, FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1, FORMAT_ERASURE_VERSION_V3, FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3};
use crate::cmd::format_erasure::format_erasure_version_detect::FormatErasureVersionDetect;
use crate::cmd::format_erasure::format_erasure_v1::FormatErasureV1;
use crate::cmd::format_erasure::format_erasure_v2::FormatErasureV2;
use crate::cmd::format_erasure::format_erasure_v3::FormatErasureV3;

// Returns formatErasure.Erasure.Version
pub fn new_format_erasure_v3(num_sets: usize, set_len: usize) -> FormatErasureV3 {
    let mut format = FormatErasureV3::default();
    format.format_meta_v1.version = FORMAT_META_VERSION_V1.to_string();
    format.format_meta_v1.format = if set_len == 1 { FORMAT_BACKEND_ERASURE_SINGLE } else { FORMAT_BACKEND_ERASURE }.to_string();
    format.format_meta_v1.id = must_get_uuid();
    format.erasure.version = FORMAT_ERASURE_VERSION_V3.to_string();
    format.erasure.distribution_algo = FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.to_string();
    format.erasure.sets = (0..num_sets).map(|_| (0..set_len).map(|_| must_get_uuid()).collect()).collect();
    format
}

// Returns format Erasure version after reading `format.json`, returns
// successfully the version only if the backend is Erasure.
pub fn format_get_backend_erasure_version(bytes: &[u8]) -> Result<String> {
    let metadata: FormatMetaV1 = gojson::from_slice(bytes)?;
    if metadata.version != FORMAT_META_VERSION_V1 {
        return Err(anyhow!("format.Version expected: {}, got: {}", FORMAT_META_VERSION_V1, metadata.version));
    }
    if metadata.format != FORMAT_BACKEND_ERASURE && metadata.format != FORMAT_BACKEND_ERASURE_SINGLE {
        return Err(anyhow!("found backend type {}, expected {} or {} - to migrate to a supported backend visit https://s3.lite/docs/operations/deployments/baremetal-migrate-fs-gateway/", metadata.format, FORMAT_BACKEND_ERASURE, FORMAT_BACKEND_ERASURE_SINGLE));
    }
    // Erasure backend found, proceed to detect version.
    let format: FormatErasureVersionDetect = gojson::from_slice(bytes)?;
    Ok(format.erasure.version)
}

// Migrates all previous versions to latest version of `format.json`,
// this code calls migration in sequence, such as V1 is migrated to V2
// first before it V2 migrates to V3.n
pub fn format_erasure_migrate(export: &str, host: &dyn EngineHost) -> Result<(Vec<u8>, std::fs::Metadata)> {
    let format_path = path_join(&[export, host.sys_dirs().meta(), FORMAT_CONFIG_FILE]);
    let (format_data, format_fi) = xioutil::read_file_with_file_info(&format_path)?;

    let version = format_get_backend_erasure_version(&format_data).map_err(|error| anyhow!("Drive {export}: {error}"))?;
    let migrated = match version.as_str() {
        // v3 is the latest version, return.
        FORMAT_ERASURE_VERSION_V3 => return Ok((format_data, format_fi)),
        // Migrate v1 => v2, proceed to v2 => v3
        FORMAT_ERASURE_VERSION_V1 => format_erasure_migrate_v1_to_v2(&format_data, &version).and_then(|migrated| format_erasure_migrate_v2_to_v3(&migrated, export, host)),
        FORMAT_ERASURE_VERSION_V2 => format_erasure_migrate_v2_to_v3(&format_data, export, host),
        _ => return Err(anyhow!("Disk {export}: unknown format version {version}")),
    }
    .map_err(|error| anyhow!("Drive {export}: {error}"))?;

    // os.WriteFile(formatPath, formatData, 0o666), then os.Lstat
    std::fs::write(&format_path, &migrated).and_then(|()| std::fs::symlink_metadata(&format_path)).map(|format_fi| (migrated, format_fi)).map_err(Error::from)
}

// Migrates version V1 of format.json to version V2 of format.json,
// migration fails upon any error.
pub fn format_erasure_migrate_v1_to_v2(data: &[u8], version: &str) -> Result<Vec<u8>> {
    if version != FORMAT_ERASURE_VERSION_V1 {
        return Err(anyhow!("format version expected {FORMAT_ERASURE_VERSION_V1}, found {version}"));
    }

    let format_v1: FormatErasureV1 = gojson::from_slice(data)?;

    let mut format_v2 = FormatErasureV2::default();
    format_v2.format_meta_v1.version = FORMAT_META_VERSION_V1.to_string();
    format_v2.format_meta_v1.format = FORMAT_BACKEND_ERASURE.to_string();
    format_v2.erasure.version = FORMAT_ERASURE_VERSION_V2.to_string();
    format_v2.erasure.distribution_algo = FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1.to_string();
    format_v2.erasure.this = format_v1.erasure.disk;
    format_v2.erasure.sets = vec![format_v1.erasure.jbod];

    gojson::to_vec(&format_v2).map_err(Error::from)
}

// Migrates V2 for format.json to V3 (Flat hierarchy for multipart)
fn format_erasure_migrate_v2_to_v3(data: &[u8], export: &str, host: &dyn EngineHost) -> Result<Vec<u8>> {
    let format_v2: FormatErasureV2 = gojson::from_slice(data)?;

    let sys = host.sys_dirs();
    let tmp_old = path_join(&[export, sys.trash(), &must_get_uuid()]);
    if let Err(error) = host.rename_all(&path_join(&[export, sys.multipart()]),
        &tmp_old, export)
        && error.to_string() != StorageError::FileNotFound.to_string() {
            boot_log_if(&GLOBAL_CONTEXT, &anyhow!("unable to rename ({} -> {}) {}, drive may be faulty please investigate",
                path_join(&[export, sys.multipart()]),
                tmp_old,
                os_err_to_file_err(error).map(|error| error.to_string()).unwrap_or_default()), &[]);
        }

    // format-V2 struct is exactly same as format-V1 except that version is "3"
    // which indicates the simplified multipart backend.
    let mut format_v3 = FormatErasureV3::default();
    format_v3.format_meta_v1.version = format_v2.format_meta_v1.version;
    format_v3.format_meta_v1.format = format_v2.format_meta_v1.format;
    format_v3.erasure = format_v2.erasure;
    format_v3.erasure.version = FORMAT_ERASURE_VERSION_V3.to_string();

    gojson::to_vec(&format_v3).map_err(Error::from)
}

// countErrs - count a specific error.
pub fn count_errs(errs: &[Option<Error>], err: Option<&dyn s3lite_errkit::ErrMatch>) -> usize {
    errs.iter()
        .filter(|actual| match (actual, err) {
            (None, None) => true,
            (Some(actual), Some(wanted)) => wanted.matches(actual),
            _ => false,
        })
        .count()
}

// Does all errors indicate we need to initialize all disks?.
pub fn should_init_erasure_disks(errs: &[Option<Error>]) -> bool {
    count_errs(errs, Some(&StorageError::UnformattedDisk)) == errs.len()
}

// Check if unformatted disks are equal to 50%+1 of all the drives.
pub fn quorum_unformatted_disks(errs: &[Option<Error>]) -> bool {
    count_errs(errs, Some(&StorageError::UnformattedDisk)) >= (errs.len() / 2) + 1
}

// loadFormatErasureAll - load all format config from all input disks in parallel.
pub async fn load_format_erasure_all(storage_disks: &[Option<Arc<dyn StorageAPI>>], heal: bool, sys_dirs: &SysDirs) -> (Vec<Option<FormatErasureV3>>, Vec<Option<Error>>) {
    // Load format from each disk in parallel
    let loads = storage_disks.iter().map(|disk| async move {
        let Some(disk) = disk else { return (None, Some(StorageError::DiskNotFound.into())) };
        let format = match load_format_erasure(disk, heal, sys_dirs).await {
            Ok(format) => format,
            Err(err) => return (None, Some(err)),
        };
        if !heal {
            // If no healing required, make the disks valid and
            // online.
            disk.set_disk_id(&format.erasure.this);
        }
        (Some(format), None)
    });

    // Return all formats and errors if any.
    futures::future::join_all(loads).await.into_iter().unzip()
}

// saveFormatErasure writes `format.json` to the drive; with a healID it also persists the healing tracker of the drive
// through the host (the heal service owns the tracker store).
pub async fn save_format_erasure(disk: &Arc<dyn StorageAPI>, format: &FormatErasureV3, heal_id: &str, host: &dyn EngineHost) -> Result<()> {
    write_format_erasure(disk, format, &host.sys_dirs()).await?;
    if heal_id.is_empty() {
        return Ok(());
    }
    let mut tracker = init_healing_tracker(disk.clone(), heal_id, &host.sys_dirs());
    host.save_healing_tracker(&Ctx::background(), &mut tracker).await
}

// writeFormatErasure marshals the format, writes it to a unique file of the drive and renames it to `format.json`.
pub(crate) async fn write_format_erasure(disk: &Arc<dyn StorageAPI>, format: &FormatErasureV3, sys_dirs: &SysDirs) -> Result<()> {
    // Marshal and write to disk (plain strings and vectors always serialize).
    let format_data = gojson::to_vec(format).unwrap_or_default();

    let tmp_format = must_get_uuid();

    // Purge any existing temporary file, okay to ignore errors here.
    let _defer_delete = {
        let disk = disk.clone();
        let tmp_format = tmp_format.clone();
        let sys_meta = sys_dirs.meta().to_string();
        scopeguard::guard((), move |_| {
            // TODO(port): defer disk.Delete(...) is async; spawned best-effort
            tokio::spawn(async move {
                let _ = disk.delete(&Ctx::background(), sys_meta, tmp_format, DeleteOptions {
                    recursive: false,
                    immediate: false,
                    ..Default::default()
                }).await;
            });
        })
    };

    // write to unique file.
    disk.write_all(&Ctx::background(), sys_dirs.meta().to_string(), tmp_format.clone(), format_data).await?;

    // Rename file `uuid.json` --> `format.json`.
    disk.rename_file(&Ctx::background(), RenameMove { src: StoragePath::new(sys_dirs.meta().to_string(), tmp_format), dst: StoragePath::new(sys_dirs.meta().to_string(), FORMAT_CONFIG_FILE.to_string()) }).await?;

    disk.set_disk_id(&format.erasure.this);
    Ok(())
}

// loadFormatErasure - loads format.json from disk.
pub async fn load_format_erasure(disk: &Arc<dyn StorageAPI>, heal: bool, sys_dirs: &SysDirs) -> Result<FormatErasureV3> {
    let data = match disk.read_all(&Ctx::background(), sys_dirs.meta().to_string(), FORMAT_CONFIG_FILE.to_string()).await {
        Ok(data) => data,
        Err(error) => {
            // 'file not found' and 'volume not found' as
            // same. 'volume not found' usually means its a fresh disk.
            if is_err(&error, &[&StorageError::FileNotFound, &StorageError::VolumeNotFound]) {
                return Err(StorageError::UnformattedDisk.into());
            }
            return Err(error);
        }
    };

    // Try to decode format json into formatConfigV1 struct.
    let format: FormatErasureV3 = gojson::from_slice(&data)?;

    if heal {
        return disk.disk_info(&Ctx::background(), DiskInfoOptions { no_op: heal, ..Default::default() }).await.map(|info| FormatErasureV3 { info, ..format });
    }

    // Success.
    Ok(format)
}

// Valid formatErasure basic versions.
pub fn check_format_erasure_value(format_erasure: &FormatErasureV3, disk: Option<&Arc<dyn StorageAPI>>) -> Result<()> {
    let disk_str = disk.map(|disk| disk.string()).unwrap_or_else(|| "<nil>".to_string());
    // Validate format version and format type.
    if format_erasure.format_meta_v1.version != FORMAT_META_VERSION_V1 {
        return Err(anyhow!("Unsupported version of backend format [{}] found on {}", format_erasure.format_meta_v1.version, disk_str));
    }
    if format_erasure.format_meta_v1.format != FORMAT_BACKEND_ERASURE && format_erasure.format_meta_v1.format != FORMAT_BACKEND_ERASURE_SINGLE {
        return Err(anyhow!("Unsupported backend format [{}] found on {}", format_erasure.format_meta_v1.format, disk_str));
    }
    if format_erasure.erasure.version != FORMAT_ERASURE_VERSION_V3 {
        return Err(anyhow!("Unsupported Erasure backend format found [{}] on {}", format_erasure.erasure.version, disk_str));
    }
    Ok(())
}

// Check all format values.
pub fn check_format_erasure_values(formats: &[Option<FormatErasureV3>], disks: &[Option<Arc<dyn StorageAPI>>], set_drive_count: usize) -> Result<()> {
    for (i, format_erasure) in formats.iter().enumerate() {
        let Some(format_erasure) = format_erasure else { continue };
        check_format_erasure_value(format_erasure, disks[i].as_ref())?;
        let disk_str = disks[i].as_ref().map(|disk| disk.string()).unwrap_or_else(|| "<nil>".to_string());
        // A format.json without any set (a damaged or foreign file) is refused, not indexed (Go: index out of range).
        let Some(set_size) = format_erasure.erasure.sets.first().map(Vec::len).filter(|size| *size > 0) else {
            return Err(anyhow!("{disk_str} drive has a format.json without erasure sets"));
        };
        if formats.len() != format_erasure.erasure.sets.len() * set_size {
            return Err(anyhow!("{} drive is already being used in another erasure deployment. (Number of drives specified: {} but the number of drives found in the {} drive's format.json: {})",
                disk_str, formats.len(), units::ordinal((i + 1) as i64), format_erasure.erasure.sets.len() * set_size));
        }
        if set_size != set_drive_count {
            return Err(anyhow!("{} drive is already formatted with {} drives per erasure set. This cannot be changed to {}", disk_str, set_size, set_drive_count));
        }
    }
    Ok(())
}
