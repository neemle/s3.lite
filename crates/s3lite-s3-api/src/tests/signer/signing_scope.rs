use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use crate::tests::signer::constants::{ISO8601_DATE_FORMAT, SIGN_V4_ALGORITHM, YYYYMMDD};
use crate::tests::signer::sign_v2::{canonical_request, sum256, sum_hmac};

/// The scope of a v4 signature: the day (`time`), the region and the service it is valid for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SigningScope<'a> {
    pub location: &'a str,
    pub time: &'a Timestamp,
    pub service_type: &'a str,
}

impl<'a> SigningScope<'a> {
pub fn new(location: &'a str, time: &'a Timestamp, service_type: &'a str) -> SigningScope<'a> {
        SigningScope { location, time, service_type }
    }

/// `<date>/<location>/<service>/aws4_request`
    pub(crate) fn scope(&self) -> String {
        format!("{}/{}/{}/aws4_request", self.time.format(YYYYMMDD), self.location, self.service_type)
    }

pub(crate) fn signing_key(&self, secret: &str) -> Vec<u8> {
        let date = sum_hmac(format!("AWS4{secret}").as_bytes(), self.time.format(YYYYMMDD).to_string().as_bytes());
        let location = sum_hmac(&date, self.location.as_bytes());
        let service = sum_hmac(&location, self.service_type.as_bytes());
        sum_hmac(&service, b"aws4_request")
    }

pub(crate) fn string_to_sign(&self, canonical_request: &str) -> String {
        let mut message = format!("{}\n{}\n", SIGN_V4_ALGORITHM, self.time.format(ISO8601_DATE_FORMAT));
        message.push_str(&self.scope());
        message.push('\n');
        message.push_str(&hex::encode(sum256(canonical_request.as_bytes())));
        message
    }

/// The hex signature of a canonical request.
    pub fn signature(&self, secret: &str, canonical_request: &str) -> String {
        hex::encode(sum_hmac(&self.signing_key(secret), self.string_to_sign(canonical_request).as_bytes()))
    }
}
