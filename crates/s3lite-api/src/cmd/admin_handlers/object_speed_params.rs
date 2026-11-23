use crate::cmd::*;
use crate::prelude::*;
use crate::domain::kernel::units;

/// What a client asks of the object speed test.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectSpeedParams {
    pub size: i64,
    pub concurrent: i64,
    pub duration: Duration,
    pub storage_class: String,
    pub bucket: String,
    pub autotune: bool,
    pub no_clear: bool,
    pub enable_sha256: bool,
    pub enable_multipart: bool,
}

impl ObjectSpeedParams {
/// The parameters of a request, with the defaults for what is missing or not a number.
    pub fn parse(form: impl Fn(&str) -> String) -> ObjectSpeedParams {
        ObjectSpeedParams {
            size: form(PEER_REST_SIZE).parse::<i64>().unwrap_or(64 * units::MIB),
            concurrent: form(PEER_REST_CONCURRENT).parse::<i64>().unwrap_or(32),
            duration: s3lite_time::parse_signed_duration(&form(PEER_REST_DURATION)).map(s3lite_time::SignedDuration::to_std).unwrap_or(Duration::from_secs(10)),
            storage_class: form(PEER_REST_STORAGE_CLASS).trim().to_string(),
            bucket: form(PEER_REST_BUCKET).trim().to_string(),
            autotune: form("autotune") == "true",
            no_clear: form("noclear") == "true",
            enable_sha256: form("enableSha256") == "true",
            enable_multipart: form("enableMultipart") == "true",
        }
    }
}
