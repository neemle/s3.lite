//! PORT OF go-src/cmd/site-replication-metadata.go (191 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use std::sync::atomic::Ordering;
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


pub(crate) fn log_bucket_config_replication(ctx: &Ctx, bucket: &str, file: &str, reason: &str, at: Timestamp, created: Timestamp, detail: &str) {
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let request = logger::ReqInfo { api: "SiteReplicationMetadata".to_string(), bucket_name: bucket.to_string().into(), ..Default::default() };
    request.append_tags("field", file);
    request.append_tags("sourceTime", &at.to_rfc3339_nano());
    request.append_tags("created", &created.to_rfc3339_nano());
    request.append_tags("detail", detail);
    repl_log_once_if(&logger::set_req_info(ctx, Arc::new(request)), Some(&anyhow!("{}", "bucket metadata replication: ".to_string() + reason)),
        &("bucket-metadata/".to_string() + bucket + "/" + file + "/" + reason), &[logger::WARNING_KIND]);
}

pub(crate) fn initial_bucket_config_replication_event(replication: &ReplState, mut metadata: BucketMetadata, file: &str) -> Result<(admin_types::SRBucketMeta, bool)> {
    let name = metadata.name.clone();
    let created = metadata.created;
    let lock_enabled = !metadata.object_lock_config_xml.is_empty();
    let (data, at) = replicated_bucket_config(&mut metadata, file);
    let state = new_bucket_config_state(&name, file, data.unwrap().clone(), *at.unwrap(), created, lock_enabled)?;
    if !state.candidate() || (state.data.is_empty() && !replication.site_replication_metadata_tombstones.load(Ordering::SeqCst)) {
        return Ok((admin_types::SRBucketMeta::default(), false));
    }
    Ok((new_bucket_config_replication_event(&name, file, &state), true))
}

pub(crate) fn bucket_config_state_from_info(bucket: &str, file: &str, metadata: &admin_types::SRBucketInfo) -> Result<BucketConfigState> {
    let mut payload: Option<String> = None;
    let mut at = Timestamp::default();
    match file {
        BUCKET_POLICY_CONFIG => {
            return new_bucket_config_state(bucket, file, metadata.policy.clone(), metadata.policy_updated_at, metadata.created_at, false);
        }
        BUCKET_TAGGING_CONFIG => {
            payload = metadata.tags.clone();
            at = metadata.tag_config_updated_at;
        }
        BUCKET_SSE_CONFIG => {
            payload = metadata.sse_config.clone();
            at = metadata.sse_config_updated_at;
        }
        BUCKET_QUOTA_CONFIG_FILE => {
            payload = metadata.quota_config.clone();
            at = metadata.quota_config_updated_at;
        }
        BUCKET_VERSIONING_CONFIG => {
            payload = metadata.versioning.clone();
            at = metadata.versioning_config_updated_at;
        }
        OBJECT_LOCK_CONFIG => {
            payload = metadata.object_lock_config.clone();
            at = metadata.object_lock_config_updated_at;
        }
        _ => {}
    }
    let mut data: Vec<u8> = Vec::new();
    if let Some(payload) = &payload {
        data = base64::engine::general_purpose::STANDARD.decode(payload)?;
    }
    let lock_enabled = metadata.object_lock_config.as_ref().is_some_and(|v| !v.is_empty());
    new_bucket_config_state(bucket, file, data, at, metadata.created_at, lock_enabled)
}

pub(crate) fn new_bucket_config_replication_event(bucket: &str, file: &str, state: &BucketConfigState) -> admin_types::SRBucketMeta {
    let mut event = admin_types::SRBucketMeta { bucket: bucket.to_string(), updated_at: state.at, ..Default::default() };
    let mut payload: Option<String> = None;
    if !state.data.is_empty() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&state.data);
        payload = Some(encoded);
    }
    match file {
        BUCKET_POLICY_CONFIG => {
            event.type_ = admin_types::SR_BUCKET_META_TYPE_POLICY.into();
            event.policy = state.data.clone();
        }
        BUCKET_TAGGING_CONFIG => {
            event.type_ = admin_types::SR_BUCKET_META_TYPE_TAGS.into();
            event.tags = payload;
        }
        BUCKET_SSE_CONFIG => {
            event.type_ = admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG.into();
            event.sse_config = payload;
        }
        BUCKET_QUOTA_CONFIG_FILE => {
            event.type_ = admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG.into();
            event.quota = state.data.clone();
        }
        BUCKET_VERSIONING_CONFIG => {
            event.type_ = admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG.into();
            event.versioning = payload;
        }
        OBJECT_LOCK_CONFIG => {
            event.type_ = admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG.into();
            event.object_lock_config = payload;
        }
        _ => {}
    }
    event
}

pub(crate) fn latest_bucket_config(bucket: &str, file: &str, info: &SrStatusInfo) -> (BucketConfigState, bool) {
    let mut latest = BucketConfigState::default();
    let mut found = false;
    if let Some(stats) = info.bucket_stats.get(bucket) {
        for (id, status) in stats.iter() {
            if !info.sites.contains_key(id) || id.is_empty() {
                continue;
            }
            let state = match bucket_config_state_from_info(bucket, file, &status.meta.sr_bucket_info) {
                Ok(s) if s.candidate() => s,
                _ => continue,
            };
            if !found || compare_bucket_config_states(&state, &latest) > 0 {
                latest = state;
                found = true;
            }
        }
    }
    (latest, found)
}

impl SiteReplicationSys {
    pub(crate) async fn heal_bucket_config(&self, ctx: &Ctx, bucket: &str, file: &str, info: &SrStatusInfo) -> Result<()> {
        let c = self;
        let (state, ok) = c.state_snapshot();
        if !ok {
            return Ok(());
        }
        let (latest, found) = latest_bucket_config(bucket, file, info);
        // Every reason keeps its own log key, so a site that did not report cannot
        // deduplicate away an unusable peer state or a real heal RPC failure for
        // the same bucket and field.
        if found {
            for id in info.sites.keys() {
                let present = info.bucket_stats.get(bucket).is_some_and(|m| m.contains_key(id));
                if !present {
                    log_bucket_config_replication(ctx, bucket, file, "unreachable", latest.at, Timestamp::default(), &("peer ".to_string() + id + " did not report"));
                }
            }
        }
        let empty = HashMap::new();
        for (id, status) in info.bucket_stats.get(bucket).unwrap_or(&empty).iter() {
            if !info.sites.contains_key(id) || id.is_empty() {
                continue;
            }
            let target = &status.meta.sr_bucket_info;
            let current = bucket_config_state_from_info(bucket, file, target);
            // A peer without the bucket reports neither a field nor a creation
            // time; bucket healing covers that normal transient. Report only a
            // state that exists and still cannot be ordered.
            let current_ok = current.as_ref().cloned().unwrap_or_default();
            if current.is_err() || (!current_ok.valid && (!current_ok.data.is_empty() || !current_ok.at.is_zero())) {
                log_bucket_config_replication(ctx, bucket, file, "indeterminate", current_ok.at, target.created_at, &("unusable peer ".to_string() + id));
            }
            // Invalid existing state still needs a diagnosis when no source can
            // be selected. Only propagation depends on having a valid source.
            if !found || target.created_at.is_zero() {
                continue;
            }
            if latest.at.is_before(target.created_at) {
                log_bucket_config_replication(ctx, bucket, file, "before-created", latest.at, target.created_at, &("peer ".to_string() + id));
                continue;
            }
            // Versioning can be normalized differently until Object Lock itself has
            // converged. Compare what this target would actually persist.
            let incoming = match new_bucket_config_state(bucket, file, latest.data.clone(), latest.at, target.created_at,
                target.object_lock_config.as_ref().is_some_and(|v| !v.is_empty())) {
                Ok(i) if i.candidate() => i,
                _ => continue,
            };
            if current.is_ok() && compare_bucket_config_states(&incoming, &current_ok) <= 0 {
                continue;
            }
            let err: Option<Error> = if *id == self.deployment_id() {
                let (_, e) = self.deps().buckets.bucket_metadata_sys.read().clone().unwrap().update_and_parse_metadata(ctx, bucket, file, latest.data.clone(), false, false, Some(latest.at)).await;
                e
            } else {
                match state.get_site_client(self.deps(), id) {
                    Ok(client) => client.replicate_bucket_meta(new_bucket_config_replication_event(bucket, file, &incoming)).await.err(),
                    Err(e) => Some(e),
                }
            };
            if let Some(err) = err {
                // A missing credential or unreachable peer must not abandon the other
                // targets simply because it happened to be visited first in this map.
                log_bucket_config_replication(ctx, bucket, file, "peer-error", latest.at, target.created_at, &("peer ".to_string() + id + ": " + &err.to_string()));
            }
        }
        Ok(())
    }
}
