//! What a successful write answers and announces: the response headers (`setPutObjHeaders`, SSE echo, checksums), the
//! object-created events with the many-versions notice, and the replication of the written object.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::IlmSlots;
use crate::ctx::event_params;
use crate::reply::Sink;
use crate::write::Write;
use s3lite_services::cmd::{audit_log_internal, extract_resp_elements, must_replicate, schedule_replication, send_event_to,
    AuditLogOptions, ObjectInfoMetaCrypt, EventArgs,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{event, handlers, hash, http as xhttp};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use std::sync::atomic::Ordering;

/// `setPutObjHeaders`: ETag, version id, the lifecycle expiration prediction and the stored checksums.
pub(crate) async fn put_headers(sink: &mut Sink, oi: &ObjectInfo, writer: &Write) {
    let (checksums, _) = oi.decrypt_checksums(HostPorts::of(writer.state), 0, &writer.head.headers).await;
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
        && let Ok(lc) = writer.state.ilm.lifecycle_sys().get_value(&oi.bucket).await
    {
        { let headers = &mut *out; lc.set_prediction_headers(headers, &oi.to_lifecycle_opts()); }
    }
    { let headers = &mut *out; hash::add_checksum_header(headers, &checksums); }
}

/// The request id the events carry as a response element (the front sets the same value on the reply).
pub(crate) fn stamp_request_id(sink: &mut Sink, writer: &Write) {
    xhttp::hdr::set(&mut sink.headers, xhttp::AMZ_REQUEST_ID, &writer.cx.info().request_id);
}

/// Sends the object-created event (and the many-versions event with its audit entry) of a finished write.
pub(crate) async fn announce(writer: &Write, name: event::Name, api: &str, oi: &ObjectInfo, sink: &mut Sink) {
    let mut evt = EventArgs {
        event_name: name,
        bucket_name: writer.bucket.clone(),
        object: oi.clone(),
        req_params: event_params(HostPorts::of(writer.state), &writer.cx.ctx, &writer.head),
        resp_elements: extract_resp_elements(&mut sink.headers),
        user_agent: writer.head.value("User-Agent"),
        host: handlers::get_source_ip(&writer.head.source()),
    };
    send_event_to(writer.state, evt.clone());
    if oi.num_versions > writer.state.scanner.scanner_excess_object_versions.load(Ordering::SeqCst) as i32 {
        evt.event_name = event::OBJECT_MANY_VERSIONS;
        send_event_to(writer.state, evt);
        audit_many_versions(HostPorts::of(writer.state), api, oi);
    }
}

fn audit_many_versions(runtime: HostPorts<'_>, api: &str, oi: &ObjectInfo) {
    audit_log_internal(
        runtime,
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
pub(crate) async fn replicate(writer: &Write, oi: &ObjectInfo, options: s3lite_services::cmd::MustReplicateOptions) {
    let dsc = must_replicate(writer.state, &writer.cx.ctx, &writer.bucket, &writer.key, options).await;
    if dsc.replicate_any() {
        schedule_replication(writer.state, &writer.cx.ctx, oi.clone(), dsc, replication::OBJECT_REPLICATION_TYPE).await;
    }
}
