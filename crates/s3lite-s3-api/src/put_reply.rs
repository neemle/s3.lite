//! What a successful write answers and announces: the response headers (`setPutObjHeaders`, SSE echo, checksums), the
//! object-created events with the many-versions notice, and the replication of the written object.
use crate::ctx::event_params;
use crate::reply::Sink;
use crate::write::Write;
use s3lite_services::cmd::{RuntimeState, 
    auditLogInternal, extractRespElements, mustReplicate, scheduleReplication, sendEventTo,
    AuditLogOptions, ObjectInfoMetaCrypt, eventArgs,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{event, handlers, hash, http as xhttp, logger};
use s3lite_services::vendor::net_http as nh;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::nullVersionID;
use std::sync::atomic::Ordering;

/// `setPutObjHeaders`: ETag, version id, the lifecycle expiration prediction and the stored checksums.
pub(crate) async fn put_headers(sink: &mut Sink, oi: &ObjectInfo, w: &Write) {
    let (checksums, _) = oi.decryptChecksums(&w.state.cfg, 0, &w.shim.Header).await;
    let checksums = checksums.unwrap_or_default();
    let out = sink.writer();
    if !oi.ETag.is_empty() {
        out.Header().Set(xhttp::ETag, &format!("\"{}\"", oi.ETag));
    }
    if !oi.VersionID.is_empty() && oi.VersionID != nullVersionID {
        out.Header().Set(xhttp::AmzVersionID, &oi.VersionID);
    }
    if !oi.Bucket.is_empty()
        && !oi.Name.is_empty()
        && let Ok(lc) = w.state.ilm.lifecycle_sys.Get(&oi.Bucket).await
    {
        crate::reply::set_headers(out, |h| lc.SetPredictionHeaders(h, &oi.ToLifecycleOpts()));
    }
    crate::reply::set_headers(out, |h| hash::AddChecksumHeader(h, &checksums));
}

/// The request id the events carry as a response element (the front sets the same value on the reply).
pub(crate) fn stamp_request_id(sink: &mut Sink, w: &Write) {
    if let Some(info) = logger::GetReqInfo(&w.cx.ctx) {
        sink.writer().Header().Set(xhttp::AmzRequestID, &info.RequestID);
    }
}

/// Sends the object-created event (and the many-versions event with its audit entry) of a finished write.
pub(crate) async fn announce(w: &Write, name: event::Name, api: &str, oi: &ObjectInfo, sink: &mut Sink) {
    let mut evt = eventArgs {
        EventName: name,
        BucketName: w.bucket.clone(),
        Object: oi.clone(),
        ReqParams: event_params(w.state, &w.cx.ctx, &w.shim),
        RespElements: extractRespElements(sink.writer()),
        UserAgent: w.shim.UserAgent(),
        Host: handlers::GetSourceIP(&w.shim),
    };
    sendEventTo(w.state, evt.clone());
    if oi.NumVersions > w.state.scanner.scanner_excess_object_versions.load(Ordering::SeqCst) as i32 {
        evt.EventName = event::ObjectManyVersions;
        sendEventTo(w.state, evt);
        audit_many_versions(&w.state.rt, api, oi);
    }
}

fn audit_many_versions(rt: &RuntimeState, api: &str, oi: &ObjectInfo) {
    auditLogInternal(
        rt,
        &s3lite_ctx::Ctx::background(),
        AuditLogOptions {
            Event: "scanner:manyversions".to_string(),
            APIName: api.to_string(),
            Bucket: oi.Bucket.clone(),
            Object: oi.Name.clone(),
            VersionID: oi.VersionID.clone(),
            Status: nh::StatusText(nh::StatusOK).to_string(),
            ..Default::default()
        },
    );
}

/// Schedules the replication of the written object when the replication rules ask for it.
pub(crate) async fn replicate(w: &Write, oi: &ObjectInfo, opts: s3lite_services::cmd::mustReplicateOptions) {
    let dsc = mustReplicate(w.state, &w.cx.ctx, &w.bucket, &w.key, opts).await;
    if dsc.ReplicateAny() {
        scheduleReplication(w.state, &w.cx.ctx, oi.clone(), dsc, replication::ObjectReplicationType).await;
    }
}
