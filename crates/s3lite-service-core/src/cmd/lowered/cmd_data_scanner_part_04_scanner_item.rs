//! Items lowered out of `cmd/data_scanner/part_04_scanner_item` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::object::ObjectRef;
use std::sync::Arc;
use crate::cmd::AuditLogOptions;
use crate::cmd::EventArgs;
use crate::cmd::HEAL_DELETE_DANGLING;
use std::collections::HashMap;
use crate::cmd::ILM_INCOMPLETE_TIER_SKIPPED;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_types::reloc::usage::ObjectV;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use crate::cmd::ScannerMetric::ScannerMetricCheckReplication;
use crate::cmd::ScannerMetric::ScannerMetricCleanAbandoned;
use crate::cmd::ScannerMetric::ScannerMetricHealCheck;
use crate::cmd::ScannerMetric::ScannerMetricILM;
use crate::cmd::ScannerService;
use anyhow::anyhow;
use crate::cmd::apply_expiry_rule;
use crate::cmd::apply_transition_rule;
use crate::cmd::audit_log_internal;
use crate::cmd::bug_log_if;
use crate::cmd::healing_log_if;
use crate::cmd::scanner_log_if;
use crate::cmd::scanner_log_once_if;
use crate::cmd::send_event_to;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_kernel::domain::kernel::color;
use crate::internal::event;
use s3lite_config::pkg::console;
use s3lite_types::reloc::usage_cache::SizeSummary;

// scannerItem represents each file while walking.
#[derive(Clone, Default)]
pub(crate) struct ScannerItem {
    pub path: String,
    pub bucket: String,     // Bucket.
    pub prefix: String,     // Only the prefix if any, does not have final object name.
    pub object_name: String, // Only the object name without prefixes.
    pub replication: ReplicationConfig,
    pub life_cycle: Option<Arc<lifecycle::Lifecycle>>,
    pub heal: ScannerItemHeal, // Has the object been selected for heal check?
    pub debug: bool,
}

#[derive(Clone, Default)]
pub(crate) struct ScannerItemHeal {
    pub enabled: bool,
    pub bitrot: bool,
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

pub(crate) static APPLY_ACTIONS_LOG_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| color::green("applyActions:"));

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
            let versions = HashMap::from([("x-minio-versions".to_string(), remaining_versions.to_string())]);
            self.alert(svc, event::OBJECT_MANY_VERSIONS, "scanner:manyversions", versions);
        }

        // Check if the cumulative size of all versions of this object is high.
        if cumulative_size >= svc.scanner.scanner_excess_object_versions_total_size.load(Ordering::SeqCst) {
            let versions = HashMap::from([
                ("x-minio-versions-count".to_string(), remaining_versions.to_string()),
                ("x-minio-versions-size".to_string(), cumulative_size.to_string()),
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
            host: svc.rt.local_node_name.read().clone(),
            resp_elements: details.clone(),
            ..Default::default()
        });

        audit_log_internal(
            &svc.rt,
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

pub(crate) type ActionsAccountingFn = Arc<dyn Fn(ObjectInfo, i64, i64, &mut SizeSummary) + Send + Sync>;

/// The lifecycle, healing and replication actions applied on the versions of a scanned object.
/// The resulting size on disk is accounted for each version.
/// The metadata will be compared to consensus on the object layer before any changes are applied.
pub(crate) struct ItemActions<'a> {
    pub item: &'a ScannerItem,
    pub svc: ScannerService,
    pub ctx: &'a Ctx,
    pub obj_api: Arc<dyn ObjectLayer>,
    pub versions: Vec<ObjectInfo>,
    pub retention: lock::Retention,
    pub summary: &'a mut SizeSummary,
    pub accounting: Option<ActionsAccountingFn>,
}

/// The lifecycle events of the versions of an object and what applying them did.
pub(crate) struct VersionEvents {
    pub versions: Vec<ObjectInfo>,
    pub options: Vec<lifecycle::ObjectOpts>,
    pub unversioned: bool,
    pub to_delete: Vec<ObjectToDelete>,
    pub noncurrent_events: Vec<lifecycle::Event>,
    pub cumulative_size: i64,
    pub remaining_versions: i64,
}

impl ItemActions<'_> {
    // applyActions will apply lifecycle checks on to a scanned item.
    // The resulting size on disk will always be returned.
    // The metadata will be compared to consensus on the object layer before any changes are applied.
    // If no metadata is supplied, -1 is returned if no action is taken.
    pub(crate) async fn apply(mut self) {
        if self.versions.is_empty() {
            return;
        }
        let versioning = match self.svc.app.buckets.bucket_versioning_sys.get_value(&self.item.bucket).await {
            Ok(versioning) => versioning,
            Err(error) => {
                scanner_log_once_if(self.ctx, error, &self.item.bucket, &[]);
                return;
            }
        };
        let versions = std::mem::take(&mut self.versions);
        if self.item.life_cycle.is_none() {
            self.apply_healing_and_replication(&versions).await;
            return;
        }
        let unversioned = !versioning.prefix_enabled(&self.item.object_path());
        self.apply_lifecycle(versions, unversioned).await;
    }

    pub(crate) fn account(&mut self, info: &ObjectInfo, size: i64, actual_size: i64) {
        if let Some(accounting) = &self.accounting {
            accounting(info.clone(), size, actual_size, &mut *self.summary);
        }
    }

    /// No ILM configured, apply healing and replication checks.
    pub(crate) async fn apply_healing_and_replication(&mut self, versions: &[ObjectInfo]) {
        // start ILM check timer
        let done = self.svc.scanner.scanner_metrics.time_n(ScannerMetricILM);
        let mut cumulative_size: i64 = 0;
        for info in versions {
            let Ok(actual_size) = info.get_actual_size().inspect_err(|error| scanner_log_if(self.ctx, error, &[])) else {
                continue;
            };
            let size = self.heal_actions(info, actual_size).await;
            // call accountingfn
            self.account(info, size, actual_size);
            cumulative_size += size;
        }
        // end ILM check timer
        done(versions.len() as i32);
        self.item.alert_excessive_versions(self.svc, versions.len(), cumulative_size);
    }

    // healActions := func(oi ObjectInfo, actualSz int64) int64 { ... }
    pub(crate) async fn heal_actions(&mut self, info: &ObjectInfo, actual_size: i64) -> i64 {
        let size = if self.item.heal.enabled { self.heal_object(info).await } else { actual_size };
        // replicate only if lifecycle rules are not applied.
        let done = self.svc.scanner.scanner_metrics.time(ScannerMetricCheckReplication);
        self.item.heal_replication(self.svc.app, self.ctx, info.duplicate(), &mut *self.summary).await;
        done();
        size
    }

    pub async fn heal_object(&self, info: &ObjectInfo) -> i64 {
        let done = self.svc.scanner.scanner_metrics.time(ScannerMetricHealCheck);
        let size = self.item.apply_healing(self.ctx, self.obj_api.clone(), info.clone()).await;
        done();
        if HEAL_DELETE_DANGLING {
            self.check_abandoned_parts().await;
        }
        size
    }

    pub async fn check_abandoned_parts(&self) {
        let done = self.svc.scanner.scanner_metrics.time(ScannerMetricCleanAbandoned);
        let object_path = self.item.object_path();
        let error = self.obj_api.check_abandoned_parts(self.ctx, &self.item.bucket, &object_path, admin_types::HealOpts { remove: HEAL_DELETE_DANGLING, ..Default::default() }).await;
        done();
        if let Err(error) = error {
            healing_log_if(self.ctx, anyhow!("unable to check object {}/{} for abandoned data: {}", self.item.bucket, object_path, error), &[&object_path]);
        }
    }

    /// Evaluates the lifecycle rules on the versions and applies the events.
    pub(crate) async fn apply_lifecycle(&mut self, versions: Vec<ObjectInfo>, unversioned: bool) {
        // start ILM check timer
        let done = self.svc.scanner.scanner_metrics.time_n(ScannerMetricILM);
        let options: Vec<lifecycle::ObjectOpts> = versions.iter().map(ObjectInfo::to_lifecycle_opts).collect();
        let events = self.evaluate(&options);
        done(versions.len() as i32); // end ILM check timer
        let Some(events) = events else {
            return;
        };

        let remaining_versions = versions.len() as i64;
        let mut run = VersionEvents { versions, options, unversioned, to_delete: Vec::new(), noncurrent_events: Vec::new(), cumulative_size: 0, remaining_versions };
        for (index, event) in events.iter().enumerate() {
            if !self.apply_event(&mut run, index, event).await {
                break;
            }
        }
        if !run.to_delete.is_empty()
            && let Some(expiry_state) = self.svc.app.ilm.expiry_state.read().as_ref()
        {
            expiry_state.enqueue_noncurrent_versions(&self.item.bucket, run.to_delete, run.noncurrent_events);
        }
        self.item.alert_excessive_versions(self.svc, run.remaining_versions as usize, run.cumulative_size);
    }

    pub(crate) fn evaluate(&self, options: &[lifecycle::ObjectOpts]) -> Option<Vec<lifecycle::Event>> {
        let evaluator = lifecycle::new_evaluator((**self.item.life_cycle.as_ref().unwrap()).clone()).with_lock_retention(Some(self.retention.clone())).with_replication_config(self.item.replication.config.clone());
        match evaluator.evaluate(options) {
            Ok(events) => Some(events),
            Err(error) => {
                // This error indicates that the objOpts passed to Eval is invalid.
                bug_log_if(self.ctx, error, &[&self.item.bucket]);
                None
            }
        }
    }

    /// The actual size of a version; the error is logged when debugging.
    pub(crate) fn actual_size_of(&self, info: &ObjectInfo) -> i64 {
        let actual_size = info.get_actual_size();
        if self.item.debug
            && let Err(resolved) = &actual_size
        {
            scanner_log_if(self.ctx, &resolved, &[]);
        }
        actual_size.unwrap_or_default()
    }

    /// Applies the event of a version. Returns false when the events of the next versions are not to be applied.
    pub(crate) async fn apply_event(&mut self, run: &mut VersionEvents, index: usize, event: &lifecycle::Event) -> bool {
        let info = run.versions[index].clone();
        let actual_size = self.actual_size_of(&info);
        let ilm = &self.svc.app.ilm;
        let mut size = actual_size;
        match event.action {
            lifecycle::DELETE_ALL_VERSIONS_ACTION | lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION => {
                self.expire_all_versions(run, index, event);
                return false;
            }
            lifecycle::DELETE_ACTION | lifecycle::DELETE_RESTORED_ACTION | lifecycle::DELETE_RESTORED_VERSION_ACTION => {
                if run.unversioned && event.action == lifecycle::DELETE_ACTION {
                    (run.remaining_versions, size) = (run.remaining_versions - 1, 0);
                }
                apply_expiry_rule(ilm, event.clone(), LC_EVENT_SRC_SCANNER, info.clone());
            }
            lifecycle::DELETE_VERSION_ACTION => size = run.expire_noncurrent(index, event),
            lifecycle::TRANSITION_ACTION | lifecycle::TRANSITION_VERSION_ACTION => {
                apply_transition_rule(ilm, event.clone(), LC_EVENT_SRC_SCANNER, info.clone());
            }
            lifecycle::NONE_ACTION => size = self.heal_actions(&info, actual_size).await,
            _ => {}
        }
        // NB fn must be called for every object version except if it is
        // expired or was a dangling object.
        self.account(&info, size, actual_size);
        run.cumulative_size += size;
        true
    }

    /// An expiry of a hot latest version purges the key, which refuses
    /// a key with a version in a remote tier: do not queue it when this
    /// pool holds one. A tiered version only another pool holds is
    /// not known here; the purge decides on it. A transitioned latest
    /// version takes the transitioned expiry, as before.
    pub(crate) fn expire_all_versions(&mut self, run: &mut VersionEvents, index: usize, event: &lifecycle::Event) {
        let latest = &run.versions[index];
        let refused = latest.transitioned_object.status.is_empty() && run.versions.iter().any(s3lite_types::cmd::ObjectInfo::delete_all_tier_refuses);
        if refused {
            self.svc.app.ilm.ilm_incomplete.add(ILM_INCOMPLETE_TIER_SKIPPED);
        } else {
            run.remaining_versions = 0;
            apply_expiry_rule(&self.svc.app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, latest.clone());
        }
        // The versions hold their space until the purge removes them,
        // which can refuse the key or stop at its budget: account each
        // at its size, with no other action. The alerts on many or
        // large versions count those of a key that is not queued.
        for version in &run.versions[index..] {
            let size = version.get_actual_size().unwrap_or_default();
            self.account(version, size, size);
            if refused {
                run.cumulative_size += size;
            }
        }
    }
}

impl VersionEvents {
    /// Noncurrent versions expiration. Returns the size that the version keeps in the accounting: none.
    pub(crate) fn expire_noncurrent(&mut self, index: usize, event: &lifecycle::Event) -> i64 {
        self.remaining_versions -= 1;
        let options = &self.options[index];
        self.to_delete.push(ObjectToDelete {
            object_v: ObjectV {
                object_name: options.name.clone(),
                version_id: options.version_id.clone(),
                ..Default::default()
            },
            ..Default::default()
        });
        self.noncurrent_events.push(event.clone());
        0
    }
}
