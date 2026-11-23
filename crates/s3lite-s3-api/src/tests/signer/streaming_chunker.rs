use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use crate::tests::signer::constants::{EMPTY_SHA256, ISO8601_DATE_FORMAT, STREAMING_PAYLOAD_HDR};
use crate::tests::signer::sign_v2::{sum256, sum_hmac};
use crate::tests::signer::signing_scope::SigningScope;

/// StreamingReader state computing the aws-chunked framing of a payload.
pub(crate) struct StreamingChunker {
    secret: String,
    location: String,
    time: Timestamp,
    prev_signature: String,
}

impl StreamingChunker {
pub fn new(secret: &str, location: &str, time: Timestamp, seed_signature: &str) -> StreamingChunker {
        StreamingChunker { secret: secret.to_string(), location: location.to_string(), time, prev_signature: seed_signature.to_string() }
    }

/// Frames one chunk (empty `data` produces the final zero-length chunk).
    pub(crate) fn chunk(&mut self, data: &[u8]) -> Vec<u8> {
        let scope = SigningScope::new(&self.location, &self.time, "s3");
        let sts = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            STREAMING_PAYLOAD_HDR,
            self.time.format(ISO8601_DATE_FORMAT),
            scope.scope(),
            self.prev_signature,
            EMPTY_SHA256,
            hex::encode(sum256(data))
        );
        let key = scope.signing_key(&self.secret);
        let signal = hex::encode(sum_hmac(&key, sts.as_bytes()));
        self.prev_signature = signal.clone();
        let mut out = Vec::with_capacity(data.len() + 100);
        out.extend_from_slice(format!("{:x};chunk-signature={}\r\n", data.len(), signal).as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
        out
    }
}
