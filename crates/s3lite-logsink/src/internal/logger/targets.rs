//! PORT OF go-src/internal/logger/targets.go (286 lines): the part that builds http and kafka targets from the
//! configuration (the registry itself lives in crate `s3lite-logger`).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::logger::target::http;
use crate::internal::logger::target::kafka;
use crate::internal::logger::target::loggertypes as types;

pub(crate) async fn init_kafka_targets(ctx: &Ctx, cfg_map: &HashMap<String, kafka::Config>) -> (Vec<Arc<dyn Target>>, Vec<Error>) {
    let mut tgts: Vec<Arc<dyn Target>> = Vec::new();
    let mut errs: Vec<Error> = Vec::new();
    for (_, l) in cfg_map.iter() {
        if l.enabled {
            let t = kafka::new(l.clone());
            tgts.push(t.clone());

            let e = t.initialize(ctx).await;
            if let Err(e) = e {
                errs.push(e);
            }
        }
    }
    (tgts, errs)
}

// UpdateHTTPWebhooks swaps system webhook targets with newly loaded ones from the cfg
pub async fn update_http_webhooks(ctx: &Ctx, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    update_http_targets(ctx, cfgs, &SYSTEM_TARGETS).await
}

// UpdateAuditWebhooks swaps audit webhook targets with newly loaded ones from the cfg
pub async fn update_audit_webhooks(ctx: &Ctx, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    update_http_targets(ctx, cfgs, &AUDIT_TARGETS).await
}

pub async fn update_http_targets(ctx: &Ctx, cfgs: &HashMap<String, http::Config>, targets_list: &TargetsList) -> Vec<Error> {
    let (tgts, mut errs) = new_http_targets(cfgs);
    let mut new_webhooks: Vec<Arc<dyn Target>> = tgts.iter().map(|t| t.clone() as Arc<dyn Target>).collect();

    let (old_targets, others) = split_targets(&targets_list.get(), types::TARGET_HTTP);
    new_webhooks.extend(others);

    migrate_to_new_targets(&old_targets, &tgts);

    for t in tgts.iter() {
        let err = t.initialize(ctx).await;
        if let Err(err) = err {
            errs.push(err);
        }
    }

    targets_list.set(new_webhooks);

    cancel_targets(&old_targets);

    errs
}

// newHTTPTargets creates the enabled http targets of cfgs; a target that cannot be created is reported instead.
fn new_http_targets(cfgs: &HashMap<String, http::Config>) -> (Vec<Arc<http::Target>>, Vec<Error>) {
    let mut errs: Vec<Error> = Vec::new();
    let mut tgts: Vec<Arc<http::Target>> = Vec::new();
    for (_, cfg) in cfgs.iter().filter(|(_, cfg)| cfg.enabled) {
        // NOTE(port): Go appends `t` even when http.New returned an error; we skip it here.
        match http::new(cfg.clone()) {
            Ok(t) => tgts.push(t),
            Err(err) => errs.push(err),
        }
    }
    (tgts, errs)
}

// migrateToNewTargets points each old http target at the new target of the same name and moves its queued entries.
fn migrate_to_new_targets(old_targets: &[Arc<dyn Target>], tgts: &[Arc<http::Target>]) {
    for old in old_targets {
        let Some(current_tgt) = old.as_any().downcast_ref::<http::Target>() else { continue };
        if let Some(new_tgt) = tgts.iter().find(|t| current_tgt.name() == t.name()) {
            current_tgt.assign_migrate_target(new_tgt.clone());
            http::create_or_adjust_global_buffer(current_tgt, new_tgt);
        }
    }
}

// UpdateAuditKafkaTargets swaps audit kafka targets with newly loaded ones from the cfg
pub async fn update_audit_kafka_targets(ctx: &Ctx, cfg: &Config) -> Vec<Error> {
    let (mut new_kafka_tgts, errs) = init_kafka_targets(ctx, &cfg.audit_kafka).await;

    // Retain webhook targets
    let (old_kafka_tgts, other_tgts) = split_targets(&AUDIT_TARGETS.get(), types::TARGET_KAFKA);
    new_kafka_tgts.extend(other_tgts);
    AUDIT_TARGETS.set(new_kafka_tgts);

    cancel_targets(&old_kafka_tgts); // cancel running targets
    errs
}
