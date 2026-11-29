//! The token of a call: `x-site-token` is the hex HMAC-SHA256 of `"<rpc path>\n<time>"` under the secret key of the account
//! named by `x-site-key`; `x-site-time` is the unix time in nanoseconds the token was made at.
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

/// Metadata key: the access key of the calling account.
pub const KEY_HEADER: &str = "x-site-key";
/// Metadata key: the unix time of the call in nanoseconds.
pub const TIME_HEADER: &str = "x-site-time";
/// Metadata key: the hex token.
pub const TOKEN_HEADER: &str = "x-site-token";
/// How far the time of a call may be from the time of the server (as the internode calls allow).
pub const MAX_SKEW: Duration = Duration::from_secs(15 * 60);

fn mac(secret: &str, path: &str, time_nanos: i64) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).expect("an HMAC takes a key of any length");
    mac.update(path.as_bytes());
    mac.update(b"\n");
    mac.update(time_nanos.to_string().as_bytes());
    mac
}

/// The token of a call to `path` (`/s3lite.site.v1.Site/Join`) made at `time_nanos`.
pub fn token(secret: &str, path: &str, time_nanos: i64) -> String {
    hex::encode(mac(secret, path, time_nanos).finalize().into_bytes())
}

/// Whether `token_hex` is the token of that call (compared in constant time).
pub fn verify(secret: &str, path: &str, time_nanos: i64, token_hex: &str) -> bool {
    hex::decode(token_hex).is_ok_and(|want| mac(secret, path, time_nanos).verify_slice(&want).is_ok())
}

/// The current unix time in nanoseconds.
pub fn now_nanos() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| i64::try_from(elapsed.as_nanos()).unwrap_or(i64::MAX))
}

/// Whether a call made at `time_nanos` is within [`MAX_SKEW`] of `now_nanos`.
pub fn skew_ok(time_nanos: i64, now_nanos: i64) -> bool {
    u128::from(time_nanos.abs_diff(now_nanos)) <= MAX_SKEW.as_nanos()
}

/// A channel that signs every call that goes through it with the credentials of an account.
#[derive(Clone)]
pub struct Signed<S> {
    inner: S,
    key: http::HeaderValue,
    secret: Arc<str>,
}

impl<S> Signed<S> {
    /// Wraps `inner` so that its calls carry the token of `key` and `secret`; a key that is no header value is an error.
    pub fn new(inner: S, key: &str, secret: &str) -> Result<Signed<S>, http::header::InvalidHeaderValue> {
        Ok(Signed { inner, key: http::HeaderValue::from_str(key)?, secret: secret.into() })
    }
}

impl<S, B> tower::Service<http::Request<B>> for Signed<S>
where
    S: tower::Service<http::Request<B>>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: http::Request<B>) -> Self::Future {
        let time = now_nanos();
        let token = http::HeaderValue::from_str(&token(&self.secret, req.uri().path(), time)).expect("a hex digest is a header value");
        let headers = req.headers_mut();
        headers.insert(KEY_HEADER, self.key.clone());
        headers.insert(TIME_HEADER, http::HeaderValue::from(time));
        headers.insert(TOKEN_HEADER, token);
        self.inner.call(req)
    }
}

#[cfg(test)]
mod tests;
