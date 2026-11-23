use crate::cmd::*;
use crate::prelude::*;
use s3lite_xmlio as xml;
use crate::internal::bucket::object::lock as objectlock;
use base64::Engine as _;
use crate::s3_client as s3c;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, Frame, StreamKind, ZipBuf, json_line, pump, stream_reply};
use crate::admin_types;
use crate::pkg::policy;
use crate::internal::bucket::{bandwidth, lifecycle, replication, versioning};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::internal::{event, kms};
use crate::s3_client::pkg::tags;
use std::collections::HashSet;
use std::io::Read;
use bytes::Bytes;
use std::time::Duration;
use crate::domain::kernel::pathx;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::admin_bucket_handlers::apply_document::validation_err;
use crate::cmd::admin_bucket_handlers::step::Step;

/// The per-target status document of a resync status.
pub(super) fn resync_info(brs: &BucketReplicationResyncStatus, arn: &str) -> ResyncTargetsInfo {
    let target = |(tarn, state): (&String, &TargetReplicationResyncStatus)| ResyncTarget {
        arn: tarn.clone(),
        reset_id: state.resync_id.clone(),
        start_time: state.start_time,
        end_time: state.last_update,
        resync_status: state.resync_status.string(),
        replicated_size: state.replicated_size,
        replicated_count: state.replicated_count,
        failed_size: state.failed_size,
        failed_count: state.failed_count,
        bucket: state.bucket.clone(),
        object: state.object.clone(),
        ..Default::default()
    };
    let wanted = brs.targets_map.iter().filter(|(tarn, _)| arn.is_empty() || *tarn == arn);
    ResyncTargetsInfo { targets: wanted.map(target).collect() }
}

/// The object the credentials check writes and removes on the target.
pub(crate) fn replication_validation_object(rt: HostPorts<'static>, rule: &replication::Rule) -> String {
    pathx::join(&[rule.prefix().as_str(), SYS_RESERVED_BUCKET, rt.node.local_node_name_hex().as_str(), "deleteme"])
}

/// The options of the probe upload: a replica of a made-up version, flagged as a validity check.
fn probe_put_options() -> s3c::PutObjectOptions {
    s3c::PutObjectOptions {
        internal: s3c::AdvancedPutOptions {
            source_version_id: must_get_uuid(),
            replication_status: s3c::REPLICATION_STATUS_REPLICA,
            source_m_time: Timestamp::now(),
            replication_request: true, // tells a replication request from a mirroring client's
            replication_validity_check: true, // set this to validate the replication config
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The options of the probe delete (of the delete marker or of the version), flagged as a validity check.
fn probe_remove_options(version_id: String, delete_marker: bool) -> s3c::RemoveObjectOptions {
    s3c::RemoveObjectOptions {
        version_id: version_id,
        internal: s3c::AdvancedRemoveOptions {
            replication_delete_marker: delete_marker,
            replication_m_time: Timestamp::now(),
            replication_status: s3c::REPLICATION_STATUS_REPLICA,
            replication_request: true, // tells a replication request from a mirroring client's
            replication_validity_check: true, // set this to validate the replication config
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The error of a probe call fails the check unless it is the permission check of the replication.
fn probe_failure(call: &AdminCall, (bucket, object): (&str, &str), err: &Error, what: &str) -> Step<()> {
    if is_replication_permission_check(&object_err_view(err, &[bucket, object])) {
        return Ok(());
    }
    Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REPLICATION_VALIDATION_ERROR, Some(&anyhow!("{what}: {err}")))))
}

/// The target of the rule must be object lock enabled when the source is: a bucket that has an object lock configuration has it
/// enabled, so the target answers with an error when it has none.
pub(super) async fn check_target_lock(call: &AdminCall, clnt: &TargetClient) -> Step<()> {
    clnt.get_object_lock_config(&call.ctx, &clnt.bucket).await.map(|_| ()).map_err(|error| validation_err(call, &error))
}

/// The target of the rule must be versioned.
pub(super) async fn check_target_versioning(call: &AdminCall, clnt: &TargetClient) -> Step<()> {
    let vcfg = clnt.get_bucket_versioning(&call.ctx, &clnt.bucket).await.map_err(|error| validation_err(call, &error))?;
    if !vcfg.enabled() {
        let why = anyhow!("target bucket {} is not versioned", clnt.bucket);
        return Err(call.fail_api(ERROR_CODES.to_api_err_with_err(ERR_REMOTE_TARGET_NOT_VERSIONED_ERROR, Some(&why))));
    }
    Ok(())
}

/// Fakes a PutObject and the removals on the target of the rule to validate the permissions of the replication user.
pub(super) async fn probe_permissions(call: &AdminCall, bucket: &str, clnt: &TargetClient, object: &str) -> Step<()> {
    let buffer: Vec<u8> = b"a".repeat(8);
    let core = s3c::Core { client: clnt.client.clone() };
    let reader = std::io::Cursor::new(buffer.clone());
    let size = buffer.len() as i64;
    let ui = match core.put_object(&call.ctx, s3lite_s3client::ObjectUpload::new(&clnt.bucket, object, reader, size), s3lite_s3client::PayloadChecksums::new("", ""), probe_put_options()).await {
        Ok(ui) => ui,
        Err(error) => {
            probe_failure(call, (bucket, object), &error, "s3:ReplicateObject permissions missing for replication user")?;
            s3c::UploadInfo::default()
        }
    };
    let removed = core.remove_object(&call.ctx, &clnt.bucket, object, probe_remove_options(ui.version_id.clone(), true)).await;
    if let Err(error) = removed {
        probe_failure(call, (bucket, object), &error, "s3:ReplicateDelete permissions missing for replication user")?;
    }
    // fake a versioned delete - to ensure deny policies are not in place
    let removed = core.remove_object(&call.ctx, &clnt.bucket, object, probe_remove_options(ui.version_id, false)).await;
    if let Err(error) = removed {
        let what = "s3:ReplicateDelete/s3:DeleteObject permissions missing for replication user";
        probe_failure(call, (bucket, object), &error, what)?;
    }
    Ok(())
}
