use super::lock_object::{parse_object_lock_retention_headers_with_clock, parse_object_retention_with_clock};
use super::*;
use ::http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::io::{self, Read};

mod bucket_default_retention_and_headers;
mod object_lock_metadata_and_legal_hold;

fn utc(text: &str) -> Timestamp {
    Timestamp(
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&chrono::Utc),
    )
}

fn config(rule: &str) -> String {
    format!("<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled>{rule}</ObjectLockConfiguration>")
}

fn default_retention(mode: &str, interval: &str) -> String {
    format!("<Rule><DefaultRetention><Mode>{mode}</Mode>{interval}</DefaultRetention></Rule>")
}

fn retention_xml(mode: &str, deadline: &str) -> String {
    format!("<Retention><Mode>{mode}</Mode><RetainUntilDate>{deadline}</RetainUntilDate></Retention>")
}

fn insert(headers: &mut HeaderMap, key: &str, value: &str) {
    headers.insert(
        HeaderName::from_bytes(key.as_bytes()).unwrap(),
        HeaderValue::from_str(value).unwrap(),
    );
}
