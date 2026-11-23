use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::cmd::admin_handlers::constants::OPERATION_TIMEOUT;

/// The counts and the size of the data, as the data usage of the backend has them.
#[derive(Default)]
pub(super) struct DataUsageSummary {
    pub(super) buckets: admin_types::Buckets,
    pub(super) objects: admin_types::Objects,
    pub(super) versions: admin_types::Versions,
    pub(super) delete_markers: admin_types::DeleteMarkers,
    pub(super) usage: admin_types::Usage,
}

impl DataUsageSummary {
pub(super) async fn load(ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>) -> DataUsageSummary {
        let usage_ctx = ctx.with_timeout(OPERATION_TIMEOUT);
        let loaded = load_data_usage_from_backend(&usage_ctx.to_token(), object_api.clone()).await;
        usage_ctx.cancel();
        match loaded {
            Ok(info) => DataUsageSummary {
                buckets: admin_types::Buckets { count: info.buckets_count, ..Default::default() },
                objects: admin_types::Objects { count: info.objects_total_count, ..Default::default() },
                versions: admin_types::Versions { count: info.versions_total_count, ..Default::default() },
                delete_markers: admin_types::DeleteMarkers { count: info.delete_markers_total_count, ..Default::default() },
                usage: admin_types::Usage { size: info.objects_total_size, ..Default::default() },
            },
            Err(err) => DataUsageSummary {
                buckets: admin_types::Buckets { error: err.to_string(), ..Default::default() },
                objects: admin_types::Objects { error: err.to_string(), ..Default::default() },
                delete_markers: admin_types::DeleteMarkers { error: err.to_string(), ..Default::default() },
                usage: admin_types::Usage { error: err.to_string(), ..Default::default() },
                ..Default::default()
            },
        }
    }
}
