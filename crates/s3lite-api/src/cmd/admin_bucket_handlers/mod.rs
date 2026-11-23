//! PORT OF go-src/cmd/admin-bucket-handlers.go (1301 lines)

#![warn(unused_must_use)]

mod constants;
mod apply_document;
mod probe_options;
mod admin_api_handlers;
mod admin_api_handlers_2;
mod exported_config;
mod import_meta_report;
mod imported_config;
mod import_metadata_fields;
mod bucket_metadata_import;
mod bucket_metadata_import_announce_merge;
mod step;
mod reset_plan;

pub(crate) use constants::REPLICATED_IMPORTS;
pub use apply_document::{apply_target_update, json_lines, or_absent, query_values};
pub(crate) use apply_document::{apply_imported_bucket_metadata, json_reply};
pub(crate) use probe_options::replication_validation_object;
pub use exported_config::ExportedConfig;
pub use import_meta_report::ImportMetaReport;
pub(crate) use imported_config::ImportedConfig;
pub(crate) use import_metadata_fields::ImportMetadataFields;

use constants::{MAX_BUCKET_METADATA_IMPORT_SIZE, MAX_BUCKET_VERSIONING_CONFIG_SIZE, MAX_TARGET_BODY_SIZE, STREAM_TICK};
use apply_document::{bad_request, cors_document, malformed_xml, policy_document, quota_document, rendered, reset_before_date, resync_target_arn, shared_metadata_hook, stamp_replicated_configs, store_document, tagging_document, validation_err, versioning_document};
use probe_options::{check_target_lock, check_target_versioning, probe_permissions, resync_info};
use bucket_metadata_import::{BucketMetadataImport};
use step::{Step};
use reset_plan::{ResetPlan};
