//! Items lowered out of `cmd/handler_api/part_02_impl_api_config` so that the crates form a DAG (services split, phase A).



use crate::cmd::ApiConfig;
use crate::cmd::LARGE_WORKER_COUNT;
use crate::cmd::ReplicationPoolOpts;
use crate::cmd::WORKER_MAX_LIMIT;
impl ApiConfig {
    pub(crate) fn get_replication_opts(&self) -> ReplicationPoolOpts {
        let fields = self.mu.read();

        if fields.replication_priority.is_empty() {
            return ReplicationPoolOpts {
                priority: "auto".to_string(),
                max_workers: WORKER_MAX_LIMIT as i32,
                max_l_workers: LARGE_WORKER_COUNT as i32,
            };
        }

        ReplicationPoolOpts {
            priority: fields.replication_priority.clone(),
            max_workers: fields.replication_max_workers as i32,
            max_l_workers: fields.replication_max_l_workers as i32,
        }
    }

    pub(crate) fn get_transition_workers(&self) -> isize {
        let fields = self.mu.read();

        if fields.transition_workers <= 0 {
            return (std::thread::available_parallelism().map_or(1, std::num::NonZero::get) / 2) as isize;
        }

        fields.transition_workers as isize
    }

    pub(crate) fn is_sync_events_enabled(&self) -> bool {
        let fields = self.mu.read();

        fields.sync_events
    }

    pub fn get_object_max_versions(&self) -> i64 {
        let fields = self.mu.read();

        if fields.object_max_versions <= 0 {
            // defaults to 'IntMax' when unset.
            return i64::MAX;
        }

        fields.object_max_versions
    }
}
