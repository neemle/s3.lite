use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    FormatLayout, check_format_erasure_value, check_format_erasure_values, close_storage_disks,
    count_errs, ec_drives_no_config, format_erasure_migrate, format_erasure_migrate_v1_to_v2,
    format_erasure_v3_check, format_get_backend_erasure_version, get_format_erasure_in_quorum,
    init_format_erasure, load_format_erasure, load_format_erasure_all, new_format_erasure_v3,
    new_heal_format_sets, quorum_unformatted_disks, save_format_erasure,
    should_init_erasure_disks,
};
use s3lite_testkit::catch_panic;
use std::collections::HashSet;

/// A host that hands the same drive out for every endpoint.
pub(super) struct OneDrive(pub(super) std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>);

impl s3lite_erasure::env::EngineHost for OneDrive {
    fn new_storage_api(
        &self,
        _endpoint: s3lite_types::cmd::Endpoint,
        _options: s3lite_erasure::env::StorageOpts,
    ) -> anyhow::Result<std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>> {
        Ok(self.0.clone())
    }
}
