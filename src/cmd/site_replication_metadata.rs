//! PORT OF go-src/cmd/site-replication-metadata.go (191 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicBool, Ordering};
use base64::Engine as _;
use crate::vendor::context::{self, Context};
use crate::vendor::time;
use crate::madmin;
use crate::internal::logger;

// Copyright (c) 2015-2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Read once at startup. Enable only after every participating node is fixed.
pub static globalSiteReplicationMetadataTombstones: AtomicBool = AtomicBool::new(false);

pub fn logBucketConfigReplication(ctx: &Context, bucket: &str, file: &str, reason: &str, at: time::Time, created: time::Time, detail: &str) {
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let req = logger::ReqInfo { API: "SiteReplicationMetadata".to_string(), BucketName: bucket.to_string().into(), ..Default::default() };
    req.AppendTags("field", file);
    req.AppendTags("sourceTime", &at.UTC().Format(time::RFC3339Nano));
    req.AppendTags("created", &created.UTC().Format(time::RFC3339Nano));
    req.AppendTags("detail", detail);
    replLogOnceIf(&logger::SetReqInfo(ctx, Arc::new(req)), Some(&anyhow!("{}", "bucket metadata replication: ".to_string() + reason)),
        &("bucket-metadata/".to_string() + bucket + "/" + file + "/" + reason), &[logger::WarningKind]);
}

pub fn initialBucketConfigReplicationEvent(mut meta: BucketMetadata, file: &str) -> Result<(madmin::SRBucketMeta, bool)> {
    let name = meta.Name.clone();
    let created = meta.Created.clone();
    let lockEnabled = meta.ObjectLockConfigXML.len() != 0;
    let (data, at) = replicatedBucketConfig(&mut meta, file);
    let state = newBucketConfigState(&name, file, data.unwrap().clone(), at.unwrap().clone(), created, lockEnabled)?;
    if !state.candidate() || (state.data.len() == 0 && !globalSiteReplicationMetadataTombstones.load(Ordering::SeqCst)) {
        return Ok((madmin::SRBucketMeta::default(), false));
    }
    Ok((newBucketConfigReplicationEvent(&name, file, &state), true))
}

pub fn bucketConfigStateFromInfo(bucket: &str, file: &str, meta: &madmin::SRBucketInfo) -> Result<bucketConfigState> {
    let mut payload: Option<String> = None;
    let mut at = time::Time::default();
    match file {
        bucketPolicyConfig => {
            return newBucketConfigState(bucket, file, meta.Policy.clone(), meta.PolicyUpdatedAt.clone(), meta.CreatedAt.clone(), false);
        }
        bucketTaggingConfig => {
            payload = meta.Tags.clone();
            at = meta.TagConfigUpdatedAt.clone();
        }
        bucketSSEConfig => {
            payload = meta.SSEConfig.clone();
            at = meta.SSEConfigUpdatedAt.clone();
        }
        bucketQuotaConfigFile => {
            payload = meta.QuotaConfig.clone();
            at = meta.QuotaConfigUpdatedAt.clone();
        }
        bucketVersioningConfig => {
            payload = meta.Versioning.clone();
            at = meta.VersioningConfigUpdatedAt.clone();
        }
        objectLockConfig => {
            payload = meta.ObjectLockConfig.clone();
            at = meta.ObjectLockConfigUpdatedAt.clone();
        }
        _ => {}
    }
    let mut data: Vec<u8> = Vec::new();
    if let Some(payload) = &payload {
        data = base64::engine::general_purpose::STANDARD.decode(payload)?;
    }
    let lockEnabled = meta.ObjectLockConfig.is_some() && meta.ObjectLockConfig.as_ref().unwrap().len() != 0;
    newBucketConfigState(bucket, file, data, at, meta.CreatedAt.clone(), lockEnabled)
}

pub fn newBucketConfigReplicationEvent(bucket: &str, file: &str, state: &bucketConfigState) -> madmin::SRBucketMeta {
    let mut event = madmin::SRBucketMeta { Bucket: bucket.to_string(), UpdatedAt: state.at.clone(), ..Default::default() };
    let mut payload: Option<String> = None;
    if state.data.len() != 0 {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&state.data);
        payload = Some(encoded);
    }
    match file {
        bucketPolicyConfig => {
            event.Type = madmin::SRBucketMetaTypePolicy.into();
            event.Policy = state.data.clone();
        }
        bucketTaggingConfig => {
            event.Type = madmin::SRBucketMetaTypeTags.into();
            event.Tags = payload;
        }
        bucketSSEConfig => {
            event.Type = madmin::SRBucketMetaTypeSSEConfig.into();
            event.SSEConfig = payload;
        }
        bucketQuotaConfigFile => {
            event.Type = madmin::SRBucketMetaTypeQuotaConfig.into();
            event.Quota = state.data.clone();
        }
        bucketVersioningConfig => {
            event.Type = madmin::SRBucketMetaTypeVersionConfig.into();
            event.Versioning = payload;
        }
        objectLockConfig => {
            event.Type = madmin::SRBucketMetaTypeObjectLockConfig.into();
            event.ObjectLockConfig = payload;
        }
        _ => {}
    }
    event
}

pub fn latestBucketConfig(bucket: &str, file: &str, info: &srStatusInfo) -> (bucketConfigState, bool) {
    let mut latest = bucketConfigState::default();
    let mut found = false;
    if let Some(stats) = info.BucketStats.get(bucket) {
        for (id, status) in stats.iter() {
            if !info.Sites.contains_key(id) || id == "" {
                continue;
            }
            let state = match bucketConfigStateFromInfo(bucket, file, &status.meta.SRBucketInfo) {
                Ok(s) if s.candidate() => s,
                _ => continue,
            };
            if !found || compareBucketConfigStates(&state, &latest) > 0 {
                latest = state;
                found = true;
            }
        }
    }
    (latest, found)
}

impl SiteReplicationSys {
    pub async fn healBucketConfig(&self, ctx: &Context, bucket: &str, file: &str, info: &srStatusInfo) -> Result<()> {
        let c = self;
        let (state, ok) = c.stateSnapshot();
        if !ok {
            return Ok(());
        }
        let (latest, found) = latestBucketConfig(bucket, file, info);
        // Every reason keeps its own log key, so a site that did not report cannot
        // deduplicate away an unusable peer state or a real heal RPC failure for
        // the same bucket and field.
        if found {
            for (id, _) in info.Sites.iter() {
                let present = info.BucketStats.get(bucket).map_or(false, |m| m.contains_key(id));
                if !present {
                    logBucketConfigReplication(ctx, bucket, file, "unreachable", latest.at.clone(), time::Time::default(), &("peer ".to_string() + id + " did not report"));
                }
            }
        }
        let empty = HashMap::new();
        for (id, status) in info.BucketStats.get(bucket).unwrap_or(&empty).iter() {
            if !info.Sites.contains_key(id) || id == "" {
                continue;
            }
            let target = &status.meta.SRBucketInfo;
            let current = bucketConfigStateFromInfo(bucket, file, target);
            // A peer without the bucket reports neither a field nor a creation
            // time; bucket healing covers that normal transient. Report only a
            // state that exists and still cannot be ordered.
            let currentOk = match &current {
                Ok(cur) => cur.clone(),
                Err(_) => bucketConfigState::default(),
            };
            if current.is_err() || (!currentOk.valid && (currentOk.data.len() != 0 || !currentOk.at.IsZero())) {
                logBucketConfigReplication(ctx, bucket, file, "indeterminate", currentOk.at.clone(), target.CreatedAt.clone(), &("unusable peer ".to_string() + id));
            }
            // Invalid existing state still needs a diagnosis when no source can
            // be selected. Only propagation depends on having a valid source.
            if !found || target.CreatedAt.IsZero() {
                continue;
            }
            if latest.at.Before(target.CreatedAt.clone()) {
                logBucketConfigReplication(ctx, bucket, file, "before-created", latest.at.clone(), target.CreatedAt.clone(), &("peer ".to_string() + id));
                continue;
            }
            // Versioning can be normalized differently until Object Lock itself has
            // converged. Compare what this target would actually persist.
            let incoming = match newBucketConfigState(bucket, file, latest.data.clone(), latest.at.clone(), target.CreatedAt.clone(),
                target.ObjectLockConfig.is_some() && target.ObjectLockConfig.as_ref().unwrap().len() != 0) {
                Ok(i) if i.candidate() => i,
                _ => continue,
            };
            if current.is_ok() && compareBucketConfigStates(&incoming, &currentOk) <= 0 {
                continue;
            }
            let err: Option<Error>;
            if *id == globalDeploymentID() {
                let (_, e) = globalBucketMetadataSys.read().clone().unwrap().updateAndParseMetadata(ctx, bucket, file, latest.data.clone(), false, false, Some(latest.at.clone())).await;
                err = e;
            } else {
                err = match state.getAdminClient(id) {
                    Ok(client) => client.SRPeerReplicateBucketMeta(newBucketConfigReplicationEvent(bucket, file, &incoming)).await.err(),
                    Err(e) => Some(e),
                };
            }
            if let Some(err) = err {
                // A missing credential or unreachable peer must not abandon the other
                // targets simply because it happened to be visited first in this map.
                logBucketConfigReplication(ctx, bucket, file, "peer-error", latest.at.clone(), target.CreatedAt.clone(), &("peer ".to_string() + id + ": " + &err.to_string()));
            }
        }
        Ok(())
    }
}
