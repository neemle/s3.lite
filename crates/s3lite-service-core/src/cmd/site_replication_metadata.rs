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


/// What a log line of the bucket metadata replication tells about one configuration of a bucket.
pub(crate) struct ReplicationNote<'note> {
    pub bucket: &'note str,
    pub file: &'note str,
    pub reason: &'note str,
    /// The time stamp the event carries.
    pub source_time: Timestamp,
    /// The creation time of the bucket on this site.
    pub created: Timestamp,
    pub detail: &'note str,
}

pub(crate) fn log_bucket_config_replication(ctx: &Ctx, note: ReplicationNote<'_>) {
    let ReplicationNote { bucket, file, reason, source_time, created, detail } = note;
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let request = logger::ReqInfo { api: "SiteReplicationMetadata".to_string(), bucket_name: bucket.to_string().into(), ..Default::default() };
    request.append_tags("field", file);
    request.append_tags("sourceTime", &source_time.to_rfc3339_nano());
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
    let state = new_bucket_config_state(BucketConfigFile { bucket: &name, file, lock_enabled }, data.unwrap().clone(), *at.unwrap(), created)?;
    if !state.candidate() || (state.data.is_empty() && !replication.site_replication_metadata_tombstones.load(Ordering::SeqCst)) {
        return Ok((admin_types::SRBucketMeta::default(), false));
    }
    Ok((new_bucket_config_replication_event(&name, file, &state), true))
}

pub(crate) fn bucket_config_state_from_info(bucket: &str, file: &str, metadata: &admin_types::SRBucketInfo) -> Result<BucketConfigState> {
    let (payload, at) = match file {
        BUCKET_POLICY_CONFIG => {
            return new_bucket_config_state(BucketConfigFile { bucket, file, lock_enabled: false }, metadata.policy.clone(), metadata.policy_updated_at, metadata.created_at);
        }
        BUCKET_TAGGING_CONFIG => (metadata.tags.clone(), metadata.tag_config_updated_at),
        BUCKET_SSE_CONFIG => (metadata.sse_config.clone(), metadata.sse_config_updated_at),
        BUCKET_QUOTA_CONFIG_FILE => (metadata.quota_config.clone(), metadata.quota_config_updated_at),
        BUCKET_VERSIONING_CONFIG => (metadata.versioning.clone(), metadata.versioning_config_updated_at),
        OBJECT_LOCK_CONFIG => (metadata.object_lock_config.clone(), metadata.object_lock_config_updated_at),
        _ => (None, Timestamp::default()),
    };
    let data = match &payload {
        Some(payload) => base64::engine::general_purpose::STANDARD.decode(payload)?,
        None => Vec::new(),
    };
    let lock_enabled = metadata.object_lock_config.as_ref().is_some_and(|config| !config.is_empty());
    new_bucket_config_state(BucketConfigFile { bucket, file, lock_enabled }, data, at, metadata.created_at)
}

pub(crate) fn new_bucket_config_replication_event(bucket: &str, file: &str, state: &BucketConfigState) -> admin_types::SRBucketMeta {
    let mut event = admin_types::SRBucketMeta { bucket: bucket.to_string(), updated_at: state.at, ..Default::default() };
    let payload = (!state.data.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(&state.data));
    match file {
        BUCKET_POLICY_CONFIG => (event.type_, event.policy) = (admin_types::SR_BUCKET_META_TYPE_POLICY.into(), state.data.clone()),
        BUCKET_TAGGING_CONFIG => (event.type_, event.tags) = (admin_types::SR_BUCKET_META_TYPE_TAGS.into(), payload),
        BUCKET_SSE_CONFIG => (event.type_, event.sse_config) = (admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG.into(), payload),
        BUCKET_QUOTA_CONFIG_FILE => (event.type_, event.quota) = (admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG.into(), state.data.clone()),
        BUCKET_VERSIONING_CONFIG => (event.type_, event.versioning) = (admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG.into(), payload),
        OBJECT_LOCK_CONFIG => (event.type_, event.object_lock_config) = (admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG.into(), payload),
        _ => {}
    }
    event
}

pub(crate) fn latest_bucket_config(bucket: &str, file: &str, info: &SrStatusInfo) -> (BucketConfigState, bool) {
    let mut latest = BucketConfigState::default();
    let mut found = false;
    if let Some(stats) = info.bucket_stats.get(bucket) {
        for (deployment_id, status) in stats.iter() {
            if !info.sites.contains_key(deployment_id) || deployment_id.is_empty() {
                continue;
            }
            let state = match bucket_config_state_from_info(bucket, file, &status.meta.sr_bucket_info) {
                Ok(state) if state.candidate() => state,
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

/// One healing of a configuration file of a bucket across the sites (healBucketConfig).
struct BucketConfigHeal<'heal> {
    site: &'heal SiteReplicationSys,
    ctx: &'heal Ctx,
    state: SrState,
    bucket: &'heal str,
    file: &'heal str,
    /// The state of the file on the site that holds the latest one, when there is such a site.
    latest: Option<BucketConfigState>,
}

impl BucketConfigHeal<'_> {
    fn log(&self, reason: &str, source_time: Timestamp, created: Timestamp, detail: &str) {
        log_bucket_config_replication(self.ctx, ReplicationNote { bucket: self.bucket, file: self.file, reason, source_time, created, detail });
    }

    /// Heals the file on one peer: the latest state is pushed to the peer when it is newer than the peer's own.
    async fn heal_peer(&self, deployment_id: &str, target: &admin_types::SRBucketInfo) {
        let current = bucket_config_state_from_info(self.bucket, self.file, target);
        // A peer without the bucket reports neither a field nor a creation
        // time; bucket healing covers that normal transient. Report only a
        // state that exists and still cannot be ordered.
        let current_state = current.as_ref().cloned().unwrap_or_default();
        if current.is_err() || (!current_state.valid && (!current_state.data.is_empty() || !current_state.at.is_zero())) {
            self.log("indeterminate", current_state.at, target.created_at, &("unusable peer ".to_string() + deployment_id));
        }
        // Invalid existing state still needs a diagnosis when no source can
        // be selected. Only propagation depends on having a valid source.
        let Some(latest) = &self.latest else { return };
        if target.created_at.is_zero() {
            return;
        }
        if latest.at.is_before(target.created_at) {
            self.log("before-created", latest.at, target.created_at, &("peer ".to_string() + deployment_id));
            return;
        }
        // Versioning can be normalized differently until Object Lock itself has
        // converged. Compare what this target would actually persist.
        let lock_enabled = target.object_lock_config.as_ref().is_some_and(|config| !config.is_empty());
        let Ok(incoming) = new_bucket_config_state(BucketConfigFile { bucket: self.bucket, file: self.file, lock_enabled }, latest.data.clone(), latest.at, target.created_at) else { return };
        if !incoming.candidate() || (current.is_ok() && compare_bucket_config_states(&incoming, &current_state) <= 0) {
            return;
        }
        if let Some(error) = self.push_to_peer(deployment_id, latest, &incoming).await {
            // A missing credential or unreachable peer must not abandon the other
            // targets simply because it happened to be visited first in this map.
            self.log("peer-error", latest.at, target.created_at, &("peer ".to_string() + deployment_id + ": " + &error.to_string()));
        }
    }

    /// Hands the state to the peer (this site stores it itself); the failure of that.
    async fn push_to_peer(&self, deployment_id: &str, latest: &BucketConfigState, incoming: &BucketConfigState) -> Option<Error> {
        let deps = self.site.deps();
        if deployment_id == self.site.deployment_id() {
            let metadata_sys = deps.buckets.bucket_metadata_sys.read().clone().unwrap();
            let (_, error) = metadata_sys.update_and_parse_metadata(self.ctx, BucketConfigChange::new(self.bucket, self.file, latest.data.clone()).unparsed().at_source_time(latest.at)).await;
            return error;
        }
        match self.state.get_site_client(deps, deployment_id) {
            Ok(client) => client.replicate_bucket_meta(new_bucket_config_replication_event(self.bucket, self.file, incoming)).await.err(),
            Err(error) => Some(error),
        }
    }
}

impl SiteReplicationSys {
    pub(crate) async fn heal_bucket_config(&self, ctx: &Ctx, bucket: &str, file: &str, info: &SrStatusInfo) -> Result<()> {
        let (state, ok) = self.state_snapshot();
        if !ok {
            return Ok(());
        }
        let (latest, found) = latest_bucket_config(bucket, file, info);
        let heal = BucketConfigHeal { site: self, ctx, state, bucket, file, latest: found.then_some(latest) };
        let empty = HashMap::new();
        let reported = info.bucket_stats.get(bucket).unwrap_or(&empty);
        // Every reason keeps its own log key, so a site that did not report cannot
        // deduplicate away an unusable peer state or a real heal RPC failure for
        // the same bucket and field.
        if let Some(latest) = &heal.latest {
            for deployment_id in info.sites.keys().filter(|deployment_id| !reported.contains_key(*deployment_id)) {
                heal.log("unreachable", latest.at, Timestamp::default(), &("peer ".to_string() + deployment_id + " did not report"));
            }
        }
        for (deployment_id, status) in reported.iter() {
            if !info.sites.contains_key(deployment_id) || deployment_id.is_empty() {
                continue;
            }
            heal.heal_peer(deployment_id, &status.meta.sr_bucket_info).await;
        }
        Ok(())
    }
}
