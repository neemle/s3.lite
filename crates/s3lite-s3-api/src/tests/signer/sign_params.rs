use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// Who signs and where: the credentials of a signature and its region (the `location` of the scope).
#[derive(Debug, Clone, Copy)]
pub struct SignParams<'a> {
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
    pub session_token: &'a str,
    pub location: &'a str,
}

impl<'a> SignParams<'a> {
pub fn new(access_key_id: &'a str, secret_access_key: &'a str, session_token: &'a str, location: &'a str) -> SignParams<'a> {
        SignParams { access_key_id, secret_access_key, session_token, location }
    }

/// Anonymous requests (no key pair) are never signed.
    pub(super) fn is_anonymous(&self) -> bool {
        self.access_key_id.is_empty() || self.secret_access_key.is_empty()
    }
}
