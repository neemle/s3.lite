//! PORT OF go-src/internal/logger/targets.go (286 lines): the part that builds http and kafka targets from the
//! configuration (the registry itself lives in crate `s3lite-logger`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::logger::target::http;
use crate::internal::logger::target::kafka;
use crate::internal::logger::target::loggertypes as types;

pub async fn initKafkaTargets(ctx: &Context, cfgMap: &HashMap<String, kafka::Config>) -> (Vec<Arc<dyn Target>>, Vec<Error>) {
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
pub async fn UpdateHTTPWebhooks(ctx: &Context, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    updateHTTPTargets(ctx, cfgs, &systemTargets).await
}

// UpdateAuditWebhooks swaps audit webhook targets with newly loaded ones from the cfg
pub async fn UpdateAuditWebhooks(ctx: &Context, cfgs: &HashMap<String, http::Config>) -> Vec<Error> {
    updateHTTPTargets(ctx, cfgs, &auditTargets).await
}

pub async fn updateHTTPTargets(ctx: &Context, cfgs: &HashMap<String, http::Config>, targetsList: &targetsList) -> Vec<Error> {
    let mut errs: Vec<Error> = Vec::new();
    let mut tgts: Vec<Arc<http::Target>> = Vec::new();
    let mut newWebhooks: Vec<Arc<dyn Target>> = Vec::new();
    for (_, cfg) in cfgs.iter() {
        if cfg.Enabled {
            // NOTE(port): Go appends `t` even when http.New returned an error; we skip it here.
            let t = match http::New(cfg.clone()) {
                Ok(t) => t,
                Err(err) => {
                    errs.push(err);
                    continue;
                }
            };
            tgts.push(t.clone());
            newWebhooks.push(t);
        }
    }

    let (oldTargets, others) = splitTargets(&targetsList.get(), types::TargetHTTP);
    newWebhooks.extend(others);

    for i in 0..oldTargets.len() {
        let currentTgt = match oldTargets[i].as_any().downcast_ref::<http::Target>() {
            Some(t) => t,
            None => continue,
        };
        let mut newTgt: Option<Arc<http::Target>>;

        for ii in 0..tgts.len() {
            if currentTgt.Name() == tgts[ii].Name() {
                newTgt = Some(tgts[ii].clone());
                currentTgt.AssignMigrateTarget(tgts[ii].clone());
                http::CreateOrAdjustGlobalBuffer(currentTgt, &tgts[ii]);
                break;
            }
        }
    }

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

// UpdateAuditKafkaTargets swaps audit kafka targets with newly loaded ones from the cfg
pub async fn UpdateAuditKafkaTargets(ctx: &Context, cfg: &Config) -> Vec<Error> {
    let (mut newKafkaTgts, errs) = initKafkaTargets(ctx, &cfg.AuditKafka).await;

    // Retain webhook targets
    let (oldKafkaTgts, otherTgts) = splitTargets(&auditTargets.get(), types::TargetKafka);
    newKafkaTgts.extend(otherTgts);
    auditTargets.set(newKafkaTgts);

    cancelTargets(&oldKafkaTgts); // cancel running targets
    errs
}
