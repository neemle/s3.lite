use crate::vendor_names;
use s3lite_time::Timestamp;
use crate::base::Result;
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use crate::header::Header;
use crate::types::{
    ErrorResponse,
    ObjectInfo,
};
use crate::request::http_err::{header_str, trim_etag};

pub(in super::super) fn parse_http_time(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    if text == "" {
        return None;
    }
    if let Ok(parsed) = DateTime::parse_from_rfc2822(text) {
        return Some(Timestamp(parsed.with_timezone(&Utc)));
    }
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(text, "%A, %d-%b-%y %H:%M:%S GMT") {
        return Some(Timestamp(DateTime::<Utc>::from_naive_utc_and_offset(parsed, Utc)));
    }
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(text, "%a %b %e %H:%M:%S %Y") {
        return Some(Timestamp(DateTime::<Utc>::from_naive_utc_and_offset(parsed, Utc)));
    }
    parse_iso_time(text)
}

pub(in super::super) fn parse_iso_time(text: &str) -> Option<Timestamp> {
    DateTime::parse_from_rfc3339(text.trim()).ok().map(|parsed| Timestamp(parsed.with_timezone(&Utc)))
}

pub(in super::super) fn wire_time0() -> Timestamp {
    Timestamp::default()
}

pub(in super::super) fn format_rfc3339_nano(timestamp: &Timestamp) -> String {
    timestamp.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

/// Builds the ObjectInfo of a HEAD / GET response (S3 client ToObjectInfo).
pub(in super::super) fn to_object_info(bucket_name: &str, object_name: &str, headers: &reqwest::header::HeaderMap) -> Result<ObjectInfo> {
    let mk_err = |message: String| header_error(bucket_name, object_name, headers, message);
    let cl = header_str(headers, "content-length");
    let size = if cl == "" { -1 } else { cl.parse::<i64>().map_err(|error| mk_err(format!("Content-Length is not an integer, failed with {error}")))? };
    let lm = header_str(headers, "last-modified");
    let mtime = if lm == "" {
        wire_time0()
    } else {
        parse_http_time(&lm).ok_or_else(|| mk_err(format!("Last-Modified time format is invalid, failed with parsing time {lm:?}")))?
    };
    let mut oi = ObjectInfo {
        e_tag: trim_etag(&header_str(headers, "etag")),
        key: object_name.to_string(),
        size: size,
        last_modified: mtime,
        content_type: header_str(headers, "content-type").trim().to_string(),
        expires: parse_http_time(&header_str(headers, "expires")).unwrap_or_else(wire_time0),
        version_id: header_str(headers, "x-amz-version-id"),
        is_delete_marker: header_str(headers, "x-amz-delete-marker") == "true",
        ..Default::default()
    };
    apply_metadata_headers(&mut oi, headers);
    apply_checksum_headers(&mut oi, headers);
    Ok(oi)
}

/// The InternalError of a HEAD / GET response whose headers cannot be understood.
fn header_error(bucket_name: &str, object_name: &str, headers: &reqwest::header::HeaderMap, msg: String) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse {
        status_code: 0,
        code: "InternalError".to_string(),
        message: msg,
        bucket_name: bucket_name.to_string(),
        key: object_name.to_string(),
        request_id: header_str(headers, "x-amz-request-id"),
        host_id: header_str(headers, "x-amz-id-2"),
        region: header_str(headers, "x-amz-bucket-region"),
        ..Default::default()
    })
}

/// Replication, storage class, expiration, restore, tags and (user) metadata of the object.
fn apply_metadata_headers(oi: &mut ObjectInfo, headers: &reqwest::header::HeaderMap) {
    let (metadata, user_metadata) = collect_metadata(headers);
    oi.replication_status = header_str(headers, "x-amz-replication-status");
    oi.replication_ready = header_str(headers, vendor_names::REPLICATION_READY.get()) == "true";
    oi.storage_class = header_str(headers, "x-amz-storage-class");
    oi.expiration = expiry_date_of(&header_str(headers, "x-amz-expiration"));
    oi.metadata = metadata;
    oi.user_metadata = user_metadata;
    oi.user_tags = match header_str(headers, "x-amz-tagging") {
        tagging if tagging != "" => super::super::pkg::tags::parse_object_tags(&tagging).map(|tags| tags.to_map()).unwrap_or_default(),
        _ => HashMap::new(),
    };
    oi.user_tag_count = header_str(headers, "x-amz-tagging-count").parse::<i32>().unwrap_or(0);
}

fn apply_checksum_headers(oi: &mut ObjectInfo, headers: &reqwest::header::HeaderMap) {
    oi.checksum_crc32 = header_str(headers, "x-amz-checksum-crc32");
    oi.checksum_crc32_c = header_str(headers, "x-amz-checksum-crc32c");
    oi.checksum_sha1 = header_str(headers, "x-amz-checksum-sha1");
    oi.checksum_sha256 = header_str(headers, "x-amz-checksum-sha256");
    oi.checksum_crc64_nvme = header_str(headers, "x-amz-checksum-crc64nvme");
}

/// Metadata: standard + amz + s3.lite headers (canonical keys), and the user metadata of `x-amz-meta-*`.
fn collect_metadata(headers: &reqwest::header::HeaderMap) -> (HashMap<String, Vec<String>>, HashMap<String, String>) {
    let mut metadata: HashMap<String, Vec<String>> = HashMap::new();
    let mut user_metadata: HashMap<String, String> = HashMap::new();
    for (k, value) in headers.iter() {
        let lk = k.as_str().to_lowercase();
        let ck = canonical_header_key(&lk);
        let value = value.to_str().unwrap_or("").to_string();
        if is_kept_header(&lk) {
            metadata.entry(ck.clone()).or_default().push(value.clone());
        }
        if lk.starts_with("x-amz-meta-") {
            user_metadata.entry(ck["X-Amz-Meta-".len()..].to_string()).or_insert(value);
        }
    }
    (metadata, user_metadata)
}

fn is_kept_header(lk: &str) -> bool {
    lk.starts_with("x-amz-")
        || vendor_names::is_vendor_header(lk)
        || matches!(lk, "content-type" | "cache-control" | "content-encoding" | "content-disposition" | "content-language" | "expires" | "etag" | "last-modified" | "content-length" | "accept-ranges" | "content-range")
}

pub(in super::super) fn canonical_header_key(lk: &str) -> String {
    let mut out = String::with_capacity(lk.len());
    let mut upper = true;
    for character in lk.chars() {
        out.push(if upper { character.to_ascii_uppercase() } else { character.to_ascii_lowercase() });
        upper = character == '-';
    }
    out
}

/// The expiry date of an x-amz-expiration value (`expiry-date="Fri, 21 Dec 2012 00:00:00 GMT", rule-id="..."`); the
/// zero time when there is none.
pub(in super::super) fn expiry_date_of(text: &str) -> Timestamp {
    let Some(start) = text.find("expiry-date=\"") else { return wire_time0() };
    let rest = &text[start + "expiry-date=\"".len()..];
    rest.find('"').and_then(|end| parse_http_time(&rest[..end])).unwrap_or_else(wire_time0)
}

pub(in super::super) fn header_map_of(headers: &reqwest::header::HeaderMap) -> Header {
    let mut out = Header::default();
    for (k, value) in headers.iter() {
        out.add_entry(canonical_header_key(k.as_str()), value.to_str().unwrap_or(""));
    }
    out
}

/// Reads up to `buf.len()` bytes; `Ok(0)` means end of stream (Go's io.EOF is folded in).
pub(in super::super) async fn read_some(reader: &mut (dyn tokio::io::AsyncRead + Unpin + Send), buffer: &mut [u8]) -> Result<usize> {
    if buffer.is_empty() {
        return Ok(0);
    }
    match tokio::io::AsyncReadExt::read(reader, buffer).await {
        Ok(n) => Ok(n),
        Err(error) => {
            let error = anyhow::Error::from(error);
            if super::super::base::is_eof(&error) { Ok(0) } else { Err(error) }
        }
    }
}
