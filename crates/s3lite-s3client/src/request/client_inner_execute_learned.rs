use s3lite_time::Timestamp;
use crate::base::Result;
use parking_lot::Mutex;
use crate::signer;
use crate::types::ErrorResponse;
use crate::request::constants::STREAM_CHUNK_SIZE;
use crate::request::http_err::{resp_to_error, set_chunked_headers};
use crate::request::signing::Signing;
use crate::request::client_inner::ClientInner;
use crate::request::buffered::Buffered;
use crate::request::pump_job::PumpJob;
use crate::request::body_chunk::BodyChunk;
use crate::request::pump::Pump;
use crate::request::sync_stream::SyncStream;
use crate::request::req_meta::ReqMeta;

impl ClientInner {
/// Region mismatch: remembers the right region of the bucket; true when it differs from the one used so far.
    pub(super) fn learned_region(&self, err_resp: &ErrorResponse, metadata: &ReqMeta) -> bool {
        let mismatch = err_resp.code == "InvalidRegion" || err_resp.code == "AuthorizationHeaderMalformed";
        if !mismatch || err_resp.region == "" || self.opts.region != "" {
            return false;
        }
        self.bucket_loc.lock().insert(metadata.bucket.clone(), err_resp.region.clone()).map(|previous| previous != err_resp.region).unwrap_or(true)
    }

/// [`ClientInner::execute`] with the body of the answer read to its end.
    pub(crate) async fn execute_buffered(&self, method: &reqwest::Method, metadata: ReqMeta) -> Result<Buffered> {
        let response = self.execute(method, metadata).await?;
        Buffered::of(response).await
    }

/// Streaming PUT (single attempt, no retry): sends `size` bytes read from `reader`.
    pub(crate) async fn execute_stream<R: tokio::io::AsyncRead + Unpin + Send>(&self, metadata: ReqMeta, reader: &mut R, size: i64) -> Result<reqwest::Response> {
        let region = self.bucket_region(&metadata.bucket).await?;
        let creds = self.opts.creds.get_value()?;
        let sg = Signing::new(&region, &creds);
        let use_chunked = !sg.is_anonymous() && !self.secure() && metadata.sha256 == "" && !metadata.unsigned;
        let mut metadata = metadata;
        let job = if use_chunked {
            // aws-chunked framing with a signature chain.
            self.chunked_put(&mut metadata, &sg, size)
        } else {
            let payload_hash = if metadata.sha256 != "" { metadata.sha256.clone() } else { signer::UNSIGNED_PAYLOAD.to_string() };
            let (url, headers) = self.prepare(&reqwest::Method::PUT, &metadata, &sg, &payload_hash);
            PumpJob { url, headers, content_length: size, size, chunker: None }
        };
        self.pump_and_send(job, reader, &metadata).await
    }

/// The signed aws-chunked PUT of `size` bytes and the chunker that frames its body.
    pub(super) fn chunked_put(&self, metadata: &mut ReqMeta, sg: &Signing<'_>, size: i64) -> PumpJob {
        set_chunked_headers(metadata, size);
        let (host, path) = self.target(&metadata.bucket, &metadata.object);
        let mut request = self.new_sign_request(&reqwest::Method::PUT, &host, &path, metadata);
        let now = Timestamp::now();
        let seed = signer::streaming_sign_v4(&mut request, &sg.params(), now);
        let chunker = signer::StreamingChunker::new(&sg.creds.secret_access_key, sg.region, now, &seed);
        let content_length = signer::streaming_size(size, STREAM_CHUNK_SIZE as i64);
        PumpJob { url: self.make_url(&host, &path, &metadata.query), headers: request.headers, content_length, size, chunker: Some(chunker) }
    }

/// Sends the request while a pump task feeds its body from `reader`; a non 2xx answer becomes an error.
    pub(super) async fn pump_and_send<R: tokio::io::AsyncRead + Unpin + Send>(&self, job: PumpJob, reader: &mut R, metadata: &ReqMeta) -> Result<reqwest::Response> {
        let (sender, receiver) = tokio::sync::mpsc::channel::<BodyChunk>(4);
        let stream = futures::stream::unfold(receiver, |mut receiver| async move { receiver.recv().await.map(|item| (item, receiver)) });
        let mut rb = self.request_builder(&reqwest::Method::PUT, &job.url, &job.headers);
        rb = rb.header("Content-Length", job.content_length.to_string()).body(reqwest::Body::wrap_stream(SyncStream(Mutex::new(Box::pin(stream)))));
        let pump = Pump { reader, size: job.size, chunker: job.chunker, tx: sender, bucket: metadata.bucket.clone(), object: metadata.object.clone() };
        let (sent, pumped) = futures::future::join(self.dispatch(rb), pump.run()).await;
        pumped?;
        let resp = sent?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(resp);
        }
        let headers = resp.headers().clone();
        let body = resp.bytes().await.unwrap_or_default();
        Err(anyhow::Error::new(resp_to_error(status, &headers, &body, &metadata.bucket, &metadata.object)))
    }
}
