//! What a successful write answers and announces: the response headers (`setPutObjHeaders`, SSE echo, checksums), the
//! object-created events with the many-versions notice, and the replication of the written object.
use crate::ctx::event_params;
use crate::reply::Sink;
use crate::write::Write;
use s3lite_services::cmd::{RuntimeState, 
    audit_log_internal, extract_resp_elements, must_replicate, schedule_replication, send_event_to,
    AuditLogOptions, ObjectInfoMetaCrypt, EventArgs,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{event, handlers, hash, http as xhttp, logger};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use std::sync::atomic::Ordering;

/// `setPutObjHeaders`: ETag, version id, the lifecycle expiration prediction and the stored checksums.
pub(crate) async fn put_headers(sink: &mut Sink, oi: &ObjectInfo, w: &Write) {
    let (checksums, _) = oi.decrypt_checksums(&w.state.cfg, 0, &w.head.headers).await;
    let checksums = checksums.unwrap_or_default();
    let out = &mut sink.headers;
    if !oi.e_tag.is_empty() {
        xhttp::hdr::set(out, xhttp::E_TAG, &format!("\"{}\"", oi.e_tag));
    }
    if !oi.version_id.is_empty() && oi.version_id != NULL_VERSION_ID {
        xhttp::hdr::set(out, xhttp::AMZ_VERSION_ID, &oi.version_id);
    }
    if !oi.bucket.is_empty()
        && !oi.name.is_empty()
        && let Ok(lc) = w.state.ilm.lifecycle_sys.get_value(&oi.bucket).await
    {
        { let h = &mut *out; lc.set_prediction_headers(h, &oi.to_lifecycle_opts()); }
    }
    { let h = &mut *out; hash::add_checksum_header(h, &checksums); }
}

/// The request id the events carry as a response element (the front sets the same value on the reply).
pub(crate) fn stamp_request_id(sink: &mut Sink, w: &Write) {
    if let Some(info) = logger::get_req_info(&w.cx.ctx) {
        xhttp::hdr::set(&mut sink.headers, xhttp::AMZ_REQUEST_ID, &info.request_id);
    }
}

/// Sends the object-created event (and the many-versions event with its audit entry) of a finished write.
pub(crate) async fn announce(w: &Write, name: event::Name, api: &str, oi: &ObjectInfo, sink: &mut Sink) {
    let mut evt = EventArgs {
        event_name: name,
        bucket_name: w.bucket.clone(),
        object: oi.clone(),
        req_params: event_params(w.state, &w.cx.ctx, &w.head),
        resp_elements: extract_resp_elements(&mut sink.headers),
        user_agent: w.head.value("User-Agent"),
        host: handlers::get_source_ip(&w.head.source()),
    };
    send_event_to(w.state, evt.clone());
    if oi.num_versions > w.state.scanner.scanner_excess_object_versions.load(Ordering::SeqCst) as i32 {
        evt.event_name = event::OBJECT_MANY_VERSIONS;
        send_event_to(w.state, evt);
        audit_many_versions(&w.state.rt, api, oi);
    }
}

fn audit_many_versions(rt: &RuntimeState, api: &str, oi: &ObjectInfo) {
    audit_log_internal(
        rt,
        &s3lite_ctx::Ctx::background(),
        AuditLogOptions {
            event: "scanner:manyversions".to_string(),
            api_name: api.to_string(),
            bucket: oi.bucket.clone(),
            object: oi.name.clone(),
            version_id: oi.version_id.clone(),
            status: "OK".to_string(),
            ..Default::default()
        },
    );
}

/// Schedules the replication of the written object when the replication rules ask for it.
pub(crate) async fn replicate(w: &Write, oi: &ObjectInfo, opts: s3lite_services::cmd::MustReplicateOptions) {
    let dsc = must_replicate(w.state, &w.cx.ctx, &w.bucket, &w.key, opts).await;
    if dsc.replicate_any() {
        schedule_replication(w.state, &w.cx.ctx, oi.clone(), dsc, replication::OBJECT_REPLICATION_TYPE).await;
    }
}
