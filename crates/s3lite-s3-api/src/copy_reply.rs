//! What a finished CopyObject answers and announces: the CopyObjectResult document, the response headers (ETag, version id,
//! lifecycle prediction, checksums, SSE parameters of the destination), the replication of the new object, the event and
//! the tiering follow-ups.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::IlmSlots;
use http::HeaderMap;
use crate::convert::{etag, non_empty, ts};
use crate::copy::Job;
use crate::put_enc::kms_headers;
use crate::put_reply::{announce, replicate, stamp_request_id};
use crate::reply::Sink;
use s3lite_services::cmd::{
    enqueue_transition_immediate, get_decrypted_e_tag, LC_EVENT_SRC_S3_COPY_OBJECT, ObjSweeper, ObjectInfoMetaCrypt, ObjectInfoMustReplicate,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{crypto, event, hash, http as xhttp};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3s::dto::{ChecksumType, CopyObjectOutput, CopyObjectResult};
use s3s::{S3Response, S3Result};
use std::collections::HashMap;

impl Job {
    pub(crate) async fn finish(self, stored: ObjectInfo, sweeper: ObjSweeper) -> S3Result<S3Response<CopyObjectOutput>> {
        let w = &self.w;
        let mut oi = stored;
        let stored_etag = oi.e_tag.clone();
        oi.e_tag = get_decrypted_e_tag(HostPorts::of(w.state), &w.head.headers, &oi, false).await;
        let checksums = oi.decrypt_checksums(HostPorts::of(w.state), 0, &destination_headers(&w.head.headers)).await.0.unwrap_or_default();
        replicate(w, &oi, oi.get_must_replicate_options(replication::OBJECT_REPLICATION_TYPE, &self.dst_opts)).await;
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, w);
        put_headers(&mut sink, &oi, &checksums, &self).await;
        sse_headers(&self, &oi, &mut sink);
        announce(w, event::OBJECT_CREATED_COPY, "CopyObject", &oi, &mut sink).await;
        self.after_write(&oi, stored_etag, sweeper);
        let mut response = S3Response::new(output(&oi, &checksums, &self.src_opts.version_id));
        sink.apply(&mut response);
        Ok(response)
    }

    /// Schedules the new version for transition when it is eligible and drops the tiered copy of the one it replaces.
    fn after_write(&self, oi: &ObjectInfo, stored_etag: String, sweeper: ObjSweeper) {
        if self.w.state.tiers.tier_config_mgr.empty() {
            return;
        }
        let (state, mut oi) = (self.w.state, oi.clone());
        oi.e_tag = stored_etag;
        tokio::spawn(async move {
            enqueue_transition_immediate(&state.ilm, oi, LC_EVENT_SRC_S3_COPY_OBJECT).await;
            sweeper.sweep(&state.ilm);
        });
    }
}

/// The request headers without the key of the copy source: they decrypt the checksums of the destination.
fn destination_headers(headers: &HeaderMap) -> HeaderMap {
    let mut destination = headers.clone();
    destination.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM);
    destination.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY);
    destination.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5);
    destination
}

/// ETag, version id, lifecycle prediction headers and the stored checksums of the destination.
async fn put_headers(sink: &mut Sink, oi: &ObjectInfo, checksums: &HashMap<String, String>, job: &Job) {
    let out = &mut sink.headers;
    if !oi.e_tag.is_empty() {
        xhttp::hdr::set(out, xhttp::E_TAG, &format!("\"{}\"", oi.e_tag));
    }
    if !oi.version_id.is_empty() && oi.version_id != NULL_VERSION_ID {
        xhttp::hdr::set(out, xhttp::AMZ_VERSION_ID, &oi.version_id);
    }
    if !oi.bucket.is_empty()
        && !oi.name.is_empty()
        && let Ok(lc) = job.w.state.ilm.lifecycle_sys().get_value(&oi.bucket).await
    {
        { let headers = &mut *out; lc.set_prediction_headers(headers, &oi.to_lifecycle_opts()); }
    }
    { let headers = &mut *out; hash::add_checksum_header(headers, checksums); }
}

/// The SSE parameters of the destination as response headers.
fn sse_headers(job: &Job, oi: &ObjectInfo, sink: &mut Sink) {
    let (kind, encrypted) = crypto::is_encrypted(&oi.user_defined);
    if !encrypted {
        return;
    }
    let (out, headers) = (&mut sink.headers, &job.w.head.headers);
    if kind == crypto::S3 {
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES);
    } else if kind == crypto::S3KMS {
        kms_headers(oi, out);
    } else if kind == crypto::SSEC {
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, &xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM));
        xhttp::hdr::set(out, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &xhttp::hdr::get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5));
    }
}

/// The CopyObjectResult document and the version of the source that was read.
fn output(oi: &ObjectInfo, cs: &HashMap<String, String>, source_version: &str) -> CopyObjectOutput {
    let get = |kind: hash::ChecksumType| cs.get(&kind.string()).cloned();
    let result = CopyObjectResult {
        e_tag: etag(&oi.e_tag),
        last_modified: Some(ts(&oi.mod_time)),
        checksum_crc32: get(hash::CHECKSUM_CRC32),
        checksum_crc32c: get(hash::CHECKSUM_CRC32_C),
        checksum_crc64nvme: get(hash::CHECKSUM_CRC64_NVME),
        checksum_sha1: get(hash::CHECKSUM_SHA1),
        checksum_sha256: get(hash::CHECKSUM_SHA256),
        checksum_type: cs.get(xhttp::AMZ_CHECKSUM_TYPE).cloned().map(ChecksumType::from),
        ..Default::default()
    };
    CopyObjectOutput { copy_object_result: Some(result), copy_source_version_id: non_empty(source_version), ..Default::default() }
}
