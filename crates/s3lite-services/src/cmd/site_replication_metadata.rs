//! PORT OF go-src/cmd/site-replication-metadata.go (191 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicBool, Ordering};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use crate::admin_types;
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


pub fn logBucketConfigReplication(ctx: &Ctx, bucket: &str, file: &str, reason: &str, at: Timestamp, created: Timestamp, detail: &str) {
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let req = logger::ReqInfo { API: "SiteReplicationMetadata".to_string(), BucketName: bucket.to_string().into(), ..Default::default() };
    req.AppendTags("field", file);
    req.AppendTags("sourceTime", &at.to_rfc3339_nano());
    req.AppendTags("created", &created.to_rfc3339_nano());
    req.AppendTags("detail", detail);
    replLogOnceIf(&logger::SetReqInfo(ctx, Arc::new(req)), Some(&anyhow!("{}", "bucket metadata replication: ".to_string() + reason)),
        &("bucket-metadata/".to_string() + bucket + "/" + file + "/" + reason), &[logger::WarningKind]);
}

pub fn initialBucketConfigReplicationEvent(repl: &ReplState, mut meta: BucketMetadata, file: &str) -> Result<(admin_types::SRBucketMeta, bool)> {
    let name = meta.Name.clone();
    let created = meta.Created;
    let lockEnabled = !meta.ObjectLockConfigXML.is_empty();
    let (data, at) = replicatedBucketConfig(&mut meta, file);
    let state = newBucketConfigState(&name, file, data.unwrap().clone(), *at.unwrap(), created, lockEnabled)?;
    if !state.candidate() || (state.data.is_empty() && !repl.site_replication_metadata_tombstones.load(Ordering::SeqCst)) {
        return Ok((admin_types::SRBucketMeta::default(), false));
    }
    Ok((newBucketConfigReplicationEvent(&name, file, &state), true))
}

pub fn bucketConfigStateFromInfo(bucket: &str, file: &str, meta: &admin_types::SRBucketInfo) -> Result<bucketConfigState> {
    let mut payload: Option<String> = None;
    let mut at = Timestamp::default();
    match file {
        bucketPolicyConfig => {
            return newBucketConfigState(bucket, file, meta.Policy.clone(), meta.PolicyUpdatedAt, meta.CreatedAt, false);
        }
        bucketTaggingConfig => {
            payload = meta.Tags.clone();
            at = meta.TagConfigUpdatedAt;
        }
        bucketSSEConfig => {
            payload = meta.SSEConfig.clone();
            at = meta.SSEConfigUpdatedAt;
        }
        bucketQuotaConfigFile => {
            payload = meta.QuotaConfig.clone();
            at = meta.QuotaConfigUpdatedAt;
        }
        bucketVersioningConfig => {
            payload = meta.Versioning.clone();
            at = meta.VersioningConfigUpdatedAt;
        }
        objectLockConfig => {
            payload = meta.ObjectLockConfig.clone();
            at = meta.ObjectLockConfigUpdatedAt;
        }
        _ => {}
    }
    let mut data: Vec<u8> = Vec::new();
    if let Some(payload) = &payload {
        data = base64::engine::general_purpose::STANDARD.decode(payload)?;
    }
    let lockEnabled = meta.ObjectLockConfig.as_ref().is_some_and(|v| !v.is_empty());
    newBucketConfigState(bucket, file, data, at, meta.CreatedAt, lockEnabled)
}

pub fn newBucketConfigReplicationEvent(bucket: &str, file: &str, state: &bucketConfigState) -> admin_types::SRBucketMeta {
    let mut event = admin_types::SRBucketMeta { Bucket: bucket.to_string(), UpdatedAt: state.at, ..Default::default() };
    let mut payload: Option<String> = None;
    if !state.data.is_empty() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&state.data);
        payload = Some(encoded);
    }
    match file {
        bucketPolicyConfig => {
            event.Type = admin_types::SRBucketMetaTypePolicy.into();
            event.Policy = state.data.clone();
        }
        bucketTaggingConfig => {
            event.Type = admin_types::SRBucketMetaTypeTags.into();
            event.Tags = payload;
        }
        bucketSSEConfig => {
            event.Type = admin_types::SRBucketMetaTypeSSEConfig.into();
            event.SSEConfig = payload;
        }
        bucketQuotaConfigFile => {
            event.Type = admin_types::SRBucketMetaTypeQuotaConfig.into();
            event.Quota = state.data.clone();
        }
        bucketVersioningConfig => {
            event.Type = admin_types::SRBucketMetaTypeVersionConfig.into();
            event.Versioning = payload;
        }
        objectLockConfig => {
            event.Type = admin_types::SRBucketMetaTypeObjectLockConfig.into();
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
            if !info.Sites.contains_key(id) || id.is_empty() {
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
    pub async fn healBucketConfig(&self, ctx: &Ctx, bucket: &str, file: &str, info: &srStatusInfo) -> Result<()> {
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
            for id in info.Sites.keys() {
                let present = info.BucketStats.get(bucket).is_some_and(|m| m.contains_key(id));
                if !present {
                    logBucketConfigReplication(ctx, bucket, file, "unreachable", latest.at, Timestamp::default(), &("peer ".to_string() + id + " did not report"));
                }
            }
        }
        let empty = HashMap::new();
        for (id, status) in info.BucketStats.get(bucket).unwrap_or(&empty).iter() {
            if !info.Sites.contains_key(id) || id.is_empty() {
                continue;
            }
            let target = &status.meta.SRBucketInfo;
            let current = bucketConfigStateFromInfo(bucket, file, target);
            // A peer without the bucket reports neither a field nor a creation
            // time; bucket healing covers that normal transient. Report only a
            // state that exists and still cannot be ordered.
            let currentOk = current.as_ref().cloned().unwrap_or_default();
            if current.is_err() || (!currentOk.valid && (!currentOk.data.is_empty() || !currentOk.at.is_zero())) {
                logBucketConfigReplication(ctx, bucket, file, "indeterminate", currentOk.at, target.CreatedAt, &("unusable peer ".to_string() + id));
            }
            // Invalid existing state still needs a diagnosis when no source can
            // be selected. Only propagation depends on having a valid source.
            if !found || target.CreatedAt.is_zero() {
                continue;
            }
            if latest.at.is_before(target.CreatedAt) {
                logBucketConfigReplication(ctx, bucket, file, "before-created", latest.at, target.CreatedAt, &("peer ".to_string() + id));
                continue;
            }
            // Versioning can be normalized differently until Object Lock itself has
            // converged. Compare what this target would actually persist.
            let incoming = match newBucketConfigState(bucket, file, latest.data.clone(), latest.at, target.CreatedAt,
                target.ObjectLockConfig.as_ref().is_some_and(|v| !v.is_empty())) {
                Ok(i) if i.candidate() => i,
                _ => continue,
            };
            if current.is_ok() && compareBucketConfigStates(&incoming, &currentOk) <= 0 {
                continue;
            }
            let err: Option<Error> = if *id == self.deployment_id() {
                let (_, e) = self.deps().buckets.bucket_metadata_sys.read().clone().unwrap().updateAndParseMetadata(ctx, bucket, file, latest.data.clone(), false, false, Some(latest.at)).await;
                e
            } else {
                match state.getSiteClient(self.deps(), id) {
                    Ok(client) => client.replicate_bucket_meta(newBucketConfigReplicationEvent(bucket, file, &incoming)).await.err(),
                    Err(e) => Some(e),
                }
            };
            if let Some(err) = err {
                // A missing credential or unreachable peer must not abandon the other
                // targets simply because it happened to be visited first in this map.
                logBucketConfigReplication(ctx, bucket, file, "peer-error", latest.at, target.CreatedAt, &("peer ".to_string() + id + ": " + &err.to_string()));
            }
        }
        Ok(())
    }
}
