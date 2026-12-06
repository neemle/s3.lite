use s3lite_admin_types as admin_types;
use crate::cmd::{
    APPLY_ACTIONS_LOG_PREFIX, AuditLogOptions, EventArgs, HEAL_DELETE_DANGLING, ScannerService,
    audit_log_internal,
    send_event_to,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use std::sync::Arc;
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::internal::event;
use s3lite_config::pkg::console;
use crate::lowered::cmd_data_scanner_scanner_item::scanner_item_heal::ScannerItemHeal;

// scannerItem represents each file while walking.
#[derive(Clone, Default)]
pub struct ScannerItem {
    pub path: String,
    pub bucket: String,     // Bucket.
    pub prefix: String,     // Only the prefix if any, does not have final object name.
    pub object_name: String, // Only the object name without prefixes.
    pub replication: ReplicationConfig,
    pub life_cycle: Option<Arc<lifecycle::Lifecycle>>,
    pub heal: ScannerItemHeal, // Has the object been selected for heal check?
    pub debug: bool,
}

impl ScannerItem {
// transformMetaDir will transform a directory to prefix/file.ext
    pub(crate) fn transform_meta_dir(&mut self) {
        let split: Vec<String> = self.prefix.split(SLASH_SEPARATOR).map(std::string::ToString::to_string).collect();
        if split.len() > 1 {
            let parts: Vec<&str> = split[..split.len() - 1].iter().map(std::string::String::as_str).collect();
            self.prefix = path_join(&parts);
        } else {
            self.prefix = String::new();
        }
        // Object name is last element
        self.object_name = split[split.len() - 1].clone();
    }
}

impl ScannerItem {
pub(crate) async fn apply_healing(&self, ctx: &Ctx, object_layer: Arc<dyn ObjectLayer>, object_info: ObjectInfo) -> i64 {
        if self.debug {
            self.debug_heal_check(&object_info.version_id);
        }
        let scan_mode = if self.heal.bitrot { admin_types::HEAL_DEEP_SCAN } else { admin_types::HEAL_NORMAL_SCAN };
        let heal_opts = admin_types::HealOpts {
            remove: HEAL_DELETE_DANGLING,
            scan_mode,
            ..Default::default()
        };
        let (result, _) = object_layer.heal_object(ctx, ObjectRef::new(&self.bucket, &self.object_path()), &object_info.version_id, heal_opts).await;
        if result.object_size > 0 {
            return result.object_size as i64;
        }
        0
    }

pub(crate) fn debug_heal_check(&self, version_id: &str) {
        if version_id.is_empty() {
            console::debugf(&format!("{} heal checking: {}/{}\n", *APPLY_ACTIONS_LOG_PREFIX, self.bucket, self.object_path()));
        } else {
            console::debugf(&format!("{} heal checking: {}/{} v({})\n", *APPLY_ACTIONS_LOG_PREFIX, self.bucket, self.object_path(), version_id));
        }
    }

pub(crate) fn alert_excessive_versions(&self, svc: ScannerService, remaining_versions: usize, cumulative_size: i64) {
        if remaining_versions >= svc.scanner.scanner_excess_object_versions.load(Ordering::SeqCst) as usize {
            let versions = HashMap::from([(s3lite_http::internal::http::SRV_VERSIONS.get().to_string(), remaining_versions.to_string())]);
            self.alert(svc, event::OBJECT_MANY_VERSIONS, "scanner:manyversions", versions);
        }

        // Check if the cumulative size of all versions of this object is high.
        if cumulative_size >= svc.scanner.scanner_excess_object_versions_total_size.load(Ordering::SeqCst) {
            let versions = HashMap::from([
                (s3lite_http::internal::http::SRV_VERSIONS_COUNT.get().to_string(), remaining_versions.to_string()),
                (s3lite_http::internal::http::SRV_VERSIONS_SIZE.get().to_string(), cumulative_size.to_string()),
            ]);
            self.alert(svc, event::OBJECT_LARGE_VERSIONS, "scanner:largeversions", versions);
        }
    }

/// Notifies the event of the scanner and writes it to the audit log.
    pub(crate) fn alert(&self, svc: ScannerService, event_name: event::Name, audit_event: &str, details: HashMap<String, String>) {
        // Notify object accessed via a GET request.
        send_event_to(svc.app, EventArgs {
            event_name,
            bucket_name: self.bucket.clone(),
            object: ObjectInfo {
                name: self.object_path(),
                ..Default::default()
            },
            user_agent: "Scanner".to_string(),
            host: svc.node.local_node_name(),
            resp_elements: details.clone(),
            ..Default::default()
        });

        audit_log_internal(
            svc.rt,
            &Ctx::default(),
            AuditLogOptions {
                event: audit_event.to_string(),
                api_name: "Scanner".to_string(),
                bucket: self.bucket.clone(),
                object: self.object_path(),
                tags: details,
                ..Default::default()
            },
        );
    }
}
