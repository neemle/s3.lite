//! The mapping of OS errors to storage errors. A drive cannot be made to fail with an I/O error, a refused access (the
//! tests run as root) or an exhausted descriptor table, so these cases are pinned on errors built from the errno.







use crate::cmd::xl_storage::error_glob::rename_part_error;
use crate::cmd::xl_storage::error_glob::glob_star;
use crate::cmd::xl_storage::err_error::delete_file_error;
use crate::cmd::xl_storage::err_error::write_open_error;
use crate::cmd::xl_storage::err_error::read_file_open_error;
use crate::cmd::xl_storage::err_error::direct_open_error;
use crate::cmd::xl_storage::err_error::rename_legacy_err;
use crate::cmd::xl_storage::err_error::almost_filled;
use crate::cmd::xl_storage::err_error::list_vols_err;
use crate::cmd::xl_storage::format_xl::format_migrate_err;
use crate::cmd::xl_storage::err_error::disk_info_err;
use crate::cmd::xl_storage::err_error::version_not_found_err;
use crate::cmd::xl_storage::err_error::{check_written, data_paths, parse_format_file};
use crate::cmd::xl_storage::err_error::ctx_canceled_err;
use crate::cmd::xl_storage::error_glob::add_renamed_version;
use crate::cmd::xl_storage::metadata_format::metadata_format;
use s3lite_ports::ports::metadata::MetadataFormat;
use crate::cmd::xl_storage::DirectWrite;
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use super::super::*;
use crate::prelude::Error;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::{new_file_info, ObjectPartInfo, RenameDataResp, XlMetaV2};
use std::sync::Arc;
use super::*;

mod os_error_mappings;
mod strict_unit_checks;
mod legacy_json_and_format_files;
mod format_file_refusals;
mod volume_names_and_glob;
mod rename_and_listing_faults;
mod metadata_rename_faults;
mod legacy_rename_and_version_delete;
mod rename_unreadable_destination;
mod metadata_cleaning;
mod delete_and_append_faults;
mod drive_counters_and_cleanups;

mod unit_helpers;
use unit_helpers::*;
mod open_drive_fixtures;
use open_drive_fixtures::*;

mod damaged_inline;
mod metadata_naming;
mod metadata_bodies;
mod metadata_loading;
mod metadata_port;
mod metadata_writing;
mod metadata_reference;
mod metadata_hostile;
mod metadata_hostile_bodies;
mod metadata_vendors;
mod metadata_lookup;
mod failing_reads;
mod os_faults;
mod crash_order;
mod stalled_calls;
mod replace_durability;
mod replace_refusals;
mod refused_access;
mod ranges;
mod shard_layout_refusals;

// ---------------------------------------------------------------------------------------------
// The names a rename, a check and a stat refuse before they touch the drive, the volumes they
// resolve first, the xl.json of a drive that was never migrated, and the rule that decides
// whether a drive is the root disk.
// ---------------------------------------------------------------------------------------------

use crate::cmd::xl_storage::err_error::get_disk_info;
