use crate::prelude::*;
use crate::*;
use crate::ObjectLayerDeps;
use crate::prelude::HashMap;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::admin_types;
use s3lite_time::Timestamp;

/// Sends the outcome of a heal pass to the trace output.
pub struct HealTrace<'a> {
    pub(super) metric: HealingMetric,
    pub(super) start_time: Timestamp,
    pub(super) object: ObjectRef<'a>,
    pub(super) options: Option<&'a admin_types::HealOpts>,
}

impl<'a> HealTrace<'a> {
pub fn new(metric: HealingMetric, start_time: Timestamp, object: ObjectRef<'a>, options: Option<&'a admin_types::HealOpts>) -> Self {
        Self { metric, start_time, object, options }
    }

pub fn publish(&self, deps: &ObjectLayerDeps, err: Option<&Error>, result: Option<&admin_types::HealResultItem>) {
        let mut trace = admin_types::TraceInfo {
            trace_type: admin_types::TRACE_HEALING,
            time: self.start_time,
            node_name: deps.node.local_node_name(),
            func_name: format!("heal.{}", healing_metric_string(self.metric)),
            duration: (Timestamp::now() - self.start_time).to_std().unwrap_or_default(),
            path: path_join(&[self.object.bucket, &decode_dir_object(self.object.object)]),
            ..Default::default()
        };
        if let Some(options) = self.options {
            let mut custom: HashMap<String, String> = HashMap::new();
            custom.insert("dry".to_string(), format!("{}", options.dry_run));
            custom.insert("remove".to_string(), format!("{}", options.remove));
            custom.insert("mode".to_string(), format!("{}", options.scan_mode));
            trace.custom = custom;
            if let Some(result) = result {
                trace.custom.insert("version-id".to_string(), result.version_id.clone());
                trace.custom.insert("disks".to_string(), (result.disk_count as i64).to_string());
                trace.bytes = result.object_size;
            }
        }
        if let Some(err) = err {
            trace.error = err.to_string();
        }
        trace.heal_result = result.cloned();
        deps.tele.trace.publish(trace);
    }
}
