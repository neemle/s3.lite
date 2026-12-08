use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::internal::{crypto, event};
use s3lite_types::reloc::replication::equals;
use crate::internal::config::storageclass;
use crate::bucket_replication::constants::COMPARED_HEADER_PREFIXES;
use crate::bucket_replication::must_replicate_options::MustReplicateOptions;
use crate::bucket_replication::delete_check::DeleteCheck;
use crate::bucket_replication::delete_replication::DeleteReplication;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;

// time.Time zero value is s3lite_time::Timestamp::default() (year 1) in this port.
pub fn t_is_zero(timestamp: &Timestamp) -> bool {
    timestamp.is_zero()
}

/// The replication config of `bucket`; none when the bucket has no config, and a failed read is logged and counts as none.
pub async fn configured_replication(buckets: &BucketsState, ctx: &Ctx, bucket: &str) -> Option<replication::Config> {
    match get_replication_config(buckets, ctx, bucket).await {
        Ok(config) => config,
        Err(error) => {
            repl_log_once_if(ctx, error, bucket, &[]);
            None
        }
    }
}

/// Notifies the listeners of `bucket` with `event_name` about `object` on behalf of the replication.
pub fn send_replication_event(app: &AppState, bucket: &str, object: ObjectInfo, event_name: event::Name) {
    send_event_to(app, EventArgs {
        event_name,
        bucket_name: bucket.to_string(),
        object,
        user_agent: "Internal: [Replication]".to_string(),
        host: app.host_ports().node.local_node_name(),
        ..Default::default()
    });
}

/// Notifies that the replication of `object` is not tracked.
pub fn send_not_tracked(app: &AppState, bucket: &str, object: ObjectInfo) {
    send_replication_event(app, bucket, object, event::OBJECT_REPLICATION_NOT_TRACKED);
}

/// Marks the endpoint of `target` offline when `error` says that the network or the host is down.
pub fn mark_offline_when_down(repl: &ReplState, target: &TargetClient, error: &Error) {
    let endpoint = target.endpoint_url();
    if s3c::is_network_or_host_down(error, true) && !repl.bucket_target_sys.is_offline(&endpoint) {
        repl.bucket_target_sys.mark_offline(&endpoint);
    }
}

/// The stamp a resynced version records: the HTTP date of now and the reset id of the target.
pub fn resync_timestamp(reset_id: &str) -> String {
    format!("{};{}", utc_now().format("%a, %d %b %Y %H:%M:%S GMT"), reset_id)
}

pub fn get_must_replicate_options(user_defined: &HashMap<String, String>, user_tags: &str, status: replication::StatusType, op: replication::Type, options: &ObjectOptions) -> MustReplicateOptions {
    let mut metadata = clone_mss(user_defined);
    if !user_tags.is_empty() {
        metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), user_tags.to_string());
    }

    MustReplicateOptions {
        meta: metadata,
        status: status,
        op_type: op,
        replication_request: options.replication_request,
    }
}

/// mustReplicate returns 2 booleans - true if object meets replication criteria and true if replication is to be done in
/// a synchronous manner.
pub async fn must_replicate(app: &'static AppState, ctx: &Ctx, bucket: &str, object: &str, mopts: MustReplicateOptions) -> ReplicateDecision {
    let mut decision = ReplicateDecision::default();
    if !replication_possible(&app.buckets, &app.infra, bucket, object, &mopts).await {
        return decision;
    }
    let Some(config) = configured_replication(&app.buckets, ctx, bucket).await else {
        return decision;
    };
    let mut options = replication::ObjectOpts {
        name: object.to_string(),
        ssec: crypto::SSEC.is_encrypted(&mopts.meta),
        replica: mopts.replication_status() == *replication::REPLICA,
        existing_object: mopts.is_existing_object_replication(),
        user_tags: mopts.meta.get(xhttp::AMZ_OBJECT_TAGGING).cloned().unwrap_or_default(),
        ..Default::default()
    };
    for arn in config.filter_target_arns(&options) {
        // the target online status should not be used here while deciding
        // whether to replicate as the target could be temporarily down
        let synchronous = app.repl.targets().get_remote_target_client(bucket, &arn).is_some_and(|target| target.replicate_sync);
        options.target_arn = arn.clone();
        decision.set(new_replicate_target_decision(&arn, config.replicate(&options), synchronous));
    }
    decision
}

/// Whether the object may be replicated at all, before its bucket config is read: the object layer is up, the prefix is
/// versioned (server-side replication is disabled on prefixes excluded from versioning by the bucket versioning extension)
/// and the request is neither a write of a replica (metadata updates excepted) nor a replication request of another cluster.
async fn replication_possible(buckets: &'static BucketsState, infra: &'static InfraState, bucket: &str, object: &str, mopts: &MustReplicateOptions) -> bool {
    // object layer not initialized we return with no decision.
    if infra.objects.clone().is_none() || !buckets.bucket_versioning_sys.prefix_enabled(bucket, object).await {
        return false;
    }
    let replica = mopts.replication_status() == *replication::REPLICA;
    // an incoming replication request on target cluster needs no decision
    !(replica && !mopts.is_metadata_replication()) && !mopts.replication_request
}

/// returns true if any of the objects being deleted qualifies for replication.
pub async fn has_replication_rules(buckets: &BucketsState, ctx: &Ctx, bucket: &str, objects: &[ObjectToDelete]) -> bool {
    let Some(config) = configured_replication(buckets, ctx, bucket).await else {
        return false;
    };
    objects.iter().any(|object| config.has_active_rules(&object.object_v.object_name, true))
}

/// returns whether object version is a deletemarker and if object qualifies for replication
pub async fn check_replicate_delete(app: &'static AppState, ctx: &Ctx, check: &DeleteCheck<'_>) -> ReplicateDecision {
    let mut decision = ReplicateDecision::default();
    let Some(config) = configured_replication(&app.buckets, ctx, check.bucket).await else {
        return decision;
    };
    // If incoming request is a replication request, it does not need to be re-replicated.
    // Skip replication if this object's prefix is excluded from being versioned.
    if check.options.replication_request || !check.options.versioned {
        return decision;
    }
    let mut options = check.object_options();
    let tgt_arns = config.filter_target_arns(&options);
    decision.targets_map = HashMap::with_capacity(tgt_arns.len());
    for arn in &tgt_arns {
        options.target_arn = arn.clone();
        let replicate = config.replicate(&options);
        let target_decision = match check.lookup_error {
            Some(_) => check.known_version_decision(arn, replicate),
            None => Some(check.live_decision(app, arn, replicate)),
        };
        if let Some(target_decision) = target_decision {
            decision.set(target_decision);
        }
    }
    decision
}

/// replicate deletes to the designated replication target if replication configuration
/// has delete marker replication or delete replication (s3.lite extension to allow deletes where version id
/// is specified) enabled.
/// Similar to bucket replication for PUT operation, soft delete (a.k.a setting delete marker) and
/// permanent deletes (by specifying a version ID in the delete operation) have three states "Pending", "Complete"
/// and "Failed" to mark the status of the replication of "DELETE" operation. All failed operations can
/// then be retried by healing. In the case of permanent deletes, until the replication is completed on the
/// target cluster, the object version is marked deleted on the source and hidden from listing. It is permanently
/// deleted from the source when the VersionPurgeStatus changes to "Complete", i.e after replication succeeds
/// on target.
/// replicateDelete replicates a delete (delete marker or version purge) to all
/// applicable targets and returns the per-target replication outcome. Callers
/// that only trigger replication may ignore the return value; the resync path
/// uses it to classify success/failure per target rather than inferring it from
/// the mere presence or absence of the target version.
pub async fn replicate_delete(app: &'static AppState, ctx: &Ctx, deletion: DeletedObjectReplicationInfo, object_api: Arc<dyn ObjectLayer>) -> ReplicatedInfos {
    DeleteReplication::new(app, ctx, deletion, object_api).run().await
}

// Adapter for the reference's nil-tolerant isErrXxx(err) helpers: applies the Rust `fn(&Error) -> bool` predicate to an
// optional error.
pub fn serr_is(f: fn(&Error) -> bool, serr: &Option<Error>) -> bool {
    match serr {
        Some(error) => f(error),
        None => false,
    }
}

/// Whether the target answered that the version is missing, or that its drives are short of quorum; the replication goes on all the same.
pub fn target_lacks_version(error: &Error) -> bool {
    is_err_object_not_found(error) || is_err_version_not_found(error) || is_err_read_quorum(error) || is_err_write_quorum(error)
}

/// Sets `name` in a header map that goes onto the wire as it is: every entry that names the same header in another
/// case (the object keeps `content-type`, the replication code writes `Content-Type`) goes first. HTTP header names
/// are case-insensitive, so two spellings would be sent as two values and the target refuses the request with
/// `duplicate header: content-type`.
pub fn set_header_once(metadata: &mut HashMap<String, String>, name: &str, value: String) {
    metadata.retain(|k, _| !k.eq_ignore_ascii_case(name));
    metadata.insert(name.to_string(), value);
}

pub fn get_copy_obj_metadata(object_info: &ObjectInfo, storage_class: &str) -> HashMap<String, String> {
    let mut metadata: HashMap<String, String> = object_info.user_defined.iter().filter(|(key, _)| is_copied_metadata(key)).map(|(key, value)| (key.clone(), value.clone())).collect();

    if !object_info.content_encoding.is_empty() {
        set_header_once(&mut metadata, xhttp::CONTENT_ENCODING, object_info.content_encoding.clone());
    }

    if !object_info.content_type.is_empty() {
        set_header_once(&mut metadata, xhttp::CONTENT_TYPE, object_info.content_type.clone());
    }

    set_header_once(&mut metadata, xhttp::AMZ_OBJECT_TAGGING, object_info.user_tags.clone());
    set_header_once(&mut metadata, xhttp::AMZ_TAG_DIRECTIVE, "REPLACE".to_string());
    set_header_once(&mut metadata, xhttp::AMZ_METADATA_DIRECTIVE, "REPLACE".to_string());

    let storage_class = if storage_class.is_empty() { object_info.storage_class.as_str() } else { storage_class };
    // drop non standard storage classes for tiering from replication
    if storage_class == storageclass::RRS || storage_class == storageclass::STANDARD {
        set_header_once(&mut metadata, xhttp::AMZ_STORAGE_CLASS, storage_class.to_string());
    }

    set_header_once(&mut metadata, xhttp::SRV_SOURCE_E_TAG.get(), object_info.e_tag.clone());
    set_header_once(&mut metadata, xhttp::SRV_SOURCE_M_TIME.get(), rfc3339_nano(&object_info.mod_time));
    set_header_once(&mut metadata, xhttp::AMZ_BUCKET_REPLICATION_STATUS, replication::REPLICA.string());
    metadata
}

/// Whether a user metadata entry of the source goes to the copy: not the internal ones, not the replication status, and not
/// the unencrypted size and MD5 (https://github.com/google/security-research/security/advisories/GHSA-76wf-9vgp-pj7w).
fn is_copied_metadata(key: &str) -> bool {
    !has_internal_prefix(key) && !equals(key, &[xhttp::AMZ_BUCKET_REPLICATION_STATUS, xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5])
}

// time.RFC3339Nano formatting (UTC) helper
pub fn rfc3339_nano(timestamp: &Timestamp) -> String {
    // time.RFC3339Nano: the fraction has no trailing zeros (chrono's AutoSi writes 0, 3, 6 or 9 digits) the
    // nanosecond format always has the nine digits of the fraction
    let formatted = timestamp.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
    let (seconds, fraction) = formatted.trim_end_matches('Z').split_once('.').unwrap_or_default();
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() { format!("{seconds}Z") } else { format!("{seconds}.{fraction}Z") }
}

/// The entries the replication keeps in sync, under lower case keys.
/// An empty object lock mode or retain-until-date records a removed retention, but
/// it is omitted from GET/HEAD response headers: setObjectHeaders() skips both keys
/// when the value is empty, and FilterObjectLockMetadata() drops them when the mode
/// is not valid. The target can therefore never report them, so treat empty and
/// absent as equal rather than as a permanent difference.
pub(super) fn comparable_metadata<'a>(entries: impl Iterator<Item = (&'a str, String)>) -> HashMap<String, String> {
    entries
        .filter(|(key, value)| !(value.is_empty() && equals(key, &[xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE])))
        .filter(|(key, _)| COMPARED_HEADER_PREFIXES.iter().any(|prefix| strings_has_prefix_fold(key, prefix)))
        .map(|(key, value)| (key.to_lowercase(), value))
        .collect()
}

#[cfg(test)]
mod tests;
