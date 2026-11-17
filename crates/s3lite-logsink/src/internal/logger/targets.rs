//! PORT OF go-src/internal/logger/targets.go (286 lines): the part that builds http and kafka targets from the
//! configuration (the registry itself lives in crate `s3lite-logger`).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::logger::target::http;
use crate::internal::logger::target::kafka;
use crate::internal::logger::target::loggertypes as types;

pub async fn initKafkaTargets(ctx: &Ctx, cfgMap: &HashMap<String, kafka::Config>) -> (Vec<Arc<dyn Target>>, Vec<Error>) {
    let mut tgts: Vec<Arc<dyn Target>> = Vec::new();
    let mut errs: Vec<Error> = Vec::new();
    for (_, l) in cfgMap.iter() {
        if l.Enabled {
            let t = kafka::New(l.clone());
            tgts.push(t.clone());

            let e = t.Init(ctx).await;
            if let Err(e) = e {
                errs.push(e);
            }
        }
    }
    (tgts, errs)
}

// UpdateHTTPWebhooks swaps system webhook targets with newly loaded ones from the cfg
pub async fn UpdateHTTPWebhooks(ctx: &Ctx, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    updateHTTPTargets(ctx, cfgs, &systemTargets).await
}

// UpdateAuditWebhooks swaps audit webhook targets with newly loaded ones from the cfg
pub async fn UpdateAuditWebhooks(ctx: &Ctx, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    updateHTTPTargets(ctx, cfgs, &auditTargets).await
}

pub async fn updateHTTPTargets(ctx: &Ctx, cfgs: &HashMap<String, http::Config>, targetsList: &targetsList) -> Vec<Error> {
    let (tgts, mut errs) = newHTTPTargets(cfgs);
    let mut newWebhooks: Vec<Arc<dyn Target>> = tgts.iter().map(|t| t.clone() as Arc<dyn Target>).collect();

    let (oldTargets, others) = splitTargets(&targetsList.get(), types::TargetHTTP);
    newWebhooks.extend(others);

    migrateToNewTargets(&oldTargets, &tgts);

    for t in tgts.iter() {
        let err = t.Init(ctx).await;
        if let Err(err) = err {
            errs.push(err);
        }
    }

    targetsList.set(newWebhooks);

    cancelTargets(&oldTargets);

    errs
}

// newHTTPTargets creates the enabled http targets of cfgs; a target that cannot be created is reported instead.
fn newHTTPTargets(cfgs: &HashMap<String, http::Config>) -> (Vec<Arc<http::Target>>, Vec<Error>) {
    let mut errs: Vec<Error> = Vec::new();
    let mut tgts: Vec<Arc<http::Target>> = Vec::new();
    for (_, cfg) in cfgs.iter().filter(|(_, cfg)| cfg.Enabled) {
        // NOTE(port): Go appends `t` even when http.New returned an error; we skip it here.
        match http::New(cfg.clone()) {
            Ok(t) => tgts.push(t),
            Err(err) => errs.push(err),
        }
    }
    (tgts, errs)
}

// migrateToNewTargets points each old http target at the new target of the same name and moves its queued entries.
fn migrateToNewTargets(oldTargets: &[Arc<dyn Target>], tgts: &[Arc<http::Target>]) {
    for old in oldTargets {
        let Some(currentTgt) = old.as_any().downcast_ref::<http::Target>() else { continue };
        if let Some(newTgt) = tgts.iter().find(|t| currentTgt.Name() == t.Name()) {
            currentTgt.AssignMigrateTarget(newTgt.clone());
            http::CreateOrAdjustGlobalBuffer(currentTgt, newTgt);
        }
    }
}

// UpdateAuditKafkaTargets swaps audit kafka targets with newly loaded ones from the cfg
pub async fn UpdateAuditKafkaTargets(ctx: &Ctx, cfg: &Config) -> Vec<Error> {
    let (mut newKafkaTgts, errs) = initKafkaTargets(ctx, &cfg.AuditKafka).await;

    // Retain webhook targets
    let (oldKafkaTgts, otherTgts) = splitTargets(&auditTargets.get(), types::TargetKafka);
    newKafkaTgts.extend(otherTgts);
    auditTargets.set(newKafkaTgts);

    cancelTargets(&oldKafkaTgts); // cancel running targets
    errs
}
