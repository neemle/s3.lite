//! What a finished CopyObject answers and announces: the CopyObjectResult document, the response headers (ETag, version id,
//! lifecycle prediction, checksums, SSE parameters of the destination), the replication of the new object, the event and
//! the tiering follow-ups.
use http::HeaderMap;
use crate::convert::{etag, non_empty, ts};
use crate::copy::Job;
use crate::put_enc::kms_headers;
use crate::put_reply::{announce, replicate, stamp_request_id};
use crate::reply::Sink;
use s3lite_services::cmd::{
    enqueueTransitionImmediate, getDecryptedETag, lcEventSrc_s3CopyObject, objSweeper, ObjectInfoMetaCrypt, ObjectInfoMustReplicate,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{crypto, event, hash, http as xhttp};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3s::dto::{ChecksumType, CopyObjectOutput, CopyObjectResult};
use s3s::{S3Response, S3Result};
use std::collections::HashMap;

impl Job {
    pub(crate) async fn finish(self, stored: ObjectInfo, sweeper: objSweeper) -> S3Result<S3Response<CopyObjectOutput>> {
        let w = &self.w;
        let mut oi = stored;
        let stored_etag = oi.ETag.clone();
        oi.ETag = getDecryptedETag(&w.state.cfg, &w.head.headers, &oi, false).await;
        let checksums = oi.decryptChecksums(&w.state.cfg, 0, &destination_headers(&w.head.headers)).await.0.unwrap_or_default();
        replicate(w, &oi, oi.getMustReplicateOptions(replication::ObjectReplicationType, &self.dst_opts)).await;
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, w);
        put_headers(&mut sink, &oi, &checksums, &self).await;
        sse_headers(&self, &oi, &mut sink);
        announce(w, event::ObjectCreatedCopy, "CopyObject", &oi, &mut sink).await;
        self.after_write(&oi, stored_etag, sweeper);
        let mut resp = S3Response::new(output(&oi, &checksums, &self.src_opts.VersionID));
        sink.apply(&mut resp);
        Ok(resp)
    }

    /// Schedules the new version for transition when it is eligible and drops the tiered copy of the one it replaces.
    fn after_write(&self, oi: &ObjectInfo, stored_etag: String, sweeper: objSweeper) {
        if self.w.state.tiers.tier_config_mgr.Empty() {
            return;
        }
        let (state, mut oi) = (self.w.state, oi.clone());
        oi.ETag = stored_etag;
        tokio::spawn(async move {
            enqueueTransitionImmediate(state, oi, lcEventSrc_s3CopyObject).await;
            sweeper.Sweep(&state.ilm);
        });
    }
}

/// The request headers without the key of the copy source: they decrypt the checksums of the destination.
fn destination_headers(h: &HeaderMap) -> HeaderMap {
    let mut dst = h.clone();
    dst.remove(xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm);
    dst.remove(xhttp::AmzServerSideEncryptionCopyCustomerKey);
    dst.remove(xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5);
    dst
}

/// ETag, version id, lifecycle prediction headers and the stored checksums of the destination.
async fn put_headers(sink: &mut Sink, oi: &ObjectInfo, checksums: &HashMap<String, String>, job: &Job) {
    let out = &mut sink.headers;
    if !oi.ETag.is_empty() {
        xhttp::hdr::set(out, xhttp::ETag, &format!("\"{}\"", oi.ETag));
    }
    if !oi.VersionID.is_empty() && oi.VersionID != nullVersionID {
        xhttp::hdr::set(out, xhttp::AmzVersionID, &oi.VersionID);
    }
    if !oi.Bucket.is_empty()
        && !oi.Name.is_empty()
        && let Ok(lc) = job.w.state.ilm.lifecycle_sys.Get(&oi.Bucket).await
    {
        { let h = &mut *out; lc.SetPredictionHeaders(h, &oi.ToLifecycleOpts()); }
    }
    { let h = &mut *out; hash::AddChecksumHeader(h, checksums); }
}

/// The SSE parameters of the destination as response headers.
fn sse_headers(job: &Job, oi: &ObjectInfo, sink: &mut Sink) {
    let (kind, encrypted) = crypto::IsEncrypted(&oi.UserDefined);
    if !encrypted {
        return;
    }
    let (out, h) = (&mut sink.headers, &job.w.head.headers);
    if kind == crypto::S3 {
        xhttp::hdr::set(out, xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionAES);
    } else if kind == crypto::S3KMS {
        kms_headers(oi, out);
    } else if kind == crypto::SSEC {
        xhttp::hdr::set(out, xhttp::AmzServerSideEncryptionCustomerAlgorithm, &xhttp::hdr::get(h, xhttp::AmzServerSideEncryptionCustomerAlgorithm));
        xhttp::hdr::set(out, xhttp::AmzServerSideEncryptionCustomerKeyMD5, &xhttp::hdr::get(h, xhttp::AmzServerSideEncryptionCustomerKeyMD5));
    }
}

/// The CopyObjectResult document and the version of the source that was read.
fn output(oi: &ObjectInfo, cs: &HashMap<String, String>, source_version: &str) -> CopyObjectOutput {
    let get = |kind: hash::ChecksumType| cs.get(&kind.String()).cloned();
    let result = CopyObjectResult {
        e_tag: etag(&oi.ETag),
        last_modified: Some(ts(&oi.ModTime)),
        checksum_crc32: get(hash::ChecksumCRC32),
        checksum_crc32c: get(hash::ChecksumCRC32C),
        checksum_crc64nvme: get(hash::ChecksumCRC64NVME),
        checksum_sha1: get(hash::ChecksumSHA1),
        checksum_sha256: get(hash::ChecksumSHA256),
        checksum_type: cs.get(xhttp::AmzChecksumType).cloned().map(ChecksumType::from),
        ..Default::default()
    };
    CopyObjectOutput { copy_object_result: Some(result), copy_source_version_id: non_empty(source_version), ..Default::default() }
}
