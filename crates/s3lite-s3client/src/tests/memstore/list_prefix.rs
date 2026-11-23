use crate::tests::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use crate::tests::memstore::state::State;
use crate::tests::memstore::stored::Stored;
use crate::tests::memstore::object_put::{md5_hex, method_not_allowed, parse_range, xml_tag};

/// The status and body for the `Range` header of the request; the error is the 416 answer.
pub(super) fn apply_range(request: &Req, mut resp: Resp, stored: Stored) -> Result<(Resp, Vec<u8>), Resp> {
    match request.header("range").and_then(|header| parse_range(header, stored.data.len())) {
        Some((range_start, bucket_part)) => {
            resp.status = 206;
            resp = resp.header("Content-Range", &format!("bytes {}-{}/{}", range_start, bucket_part, stored.data.len()));
            Ok((resp, stored.data[range_start..=bucket_part].to_vec()))
        }
        None if request.header("range").is_some() => Err(Resp::error(416, "InvalidRange", "range not satisfiable")),
        None => Ok((resp, stored.data)),
    }
}

pub(super) fn head_response(mut resp: Resp, body: &[u8]) -> Resp {
    resp = resp.header("Content-Length", &body.len().to_string());
    resp.body = Vec::new();
    resp
}

pub(super) fn pct(text: &str) -> String {
    percent_encoding::percent_decode_str(text).decode_utf8_lossy().to_string()
}

fn is_list_request(request: &Req) -> bool {
    request.has_query("list-type") || request.has_query("prefix") || request.has_query("delimiter") || request.has_query("versions")
}

fn delete_objects(state: &mut State, request: &Req, bucket: &str) -> Resp {
    let body = request.body_str();
    let mut errors = String::new();
    for k in xml_tag(&body, "Key") {
        if k.starts_with("fail-") {
            errors.push_str(&format!("<Error><Key>{k}</Key><Code>AccessDenied</Code><Message>denied</Message></Error>"));
        } else {
            state.objects.remove(&format!("{bucket}/{k}"));
        }
    }
    Resp::xml(200, &format!("<DeleteResult>{errors}</DeleteResult>"))
}

pub(super) fn bucket_level(state: &mut State, request: &Req, bucket: &str) -> Resp {
    match request.method.as_str() {
        "PUT" | "HEAD" => Resp::ok(),
        "DELETE" => Resp::new(204),
        "POST" if request.has_query("delete") => delete_objects(state, request, bucket),
        "GET" if is_list_request(request) => list(state, request, bucket),
        _ => method_not_allowed(),
    }
}

/// The common prefix a key rolls up into for the delimiter, if it has one after the prefix.
fn delimiter_prefix(key: &str, prefix: &str, delimiter: &str) -> Option<String> {
    if delimiter.is_empty() {
        return None;
    }
    let i = key[prefix.len()..].find(delimiter)?;
    Some(format!("{}{}", prefix, &key[prefix.len()..prefix.len() + i + delimiter.len()]))
}

fn push_common_prefix(entries: &mut Vec<(String, Option<&Stored>)>, common_prefix: String) {
    if entries.last().is_some_and(|(k, stored)| stored.is_none() && *k == common_prefix) {
        return;
    }
    entries.push((common_prefix, None));
}

fn collect_entries<'a>(state: &'a State, bprefix: &str, prefix: &str, delimiter: &str) -> Vec<(String, Option<&'a Stored>)> {
    let mut entries: Vec<(String, Option<&Stored>)> = Vec::new();
    for (full, stored) in state.objects.range(format!("{}{}", bprefix, prefix)..) {
        let Some(key) = full.strip_prefix(bprefix) else { break };
        if !key.starts_with(prefix) {
            break;
        }
        match delimiter_prefix(key, prefix, delimiter) {
            Some(common_prefix) => push_common_prefix(&mut entries, common_prefix),
            None => entries.push((key.to_string(), Some(stored))),
        }
    }
    entries
}

fn append_next_marker(x: &mut String, request: &Req, last: &str) {
    if request.has_query("versions") {
        x.push_str(&format!("<NextKeyMarker>{last}</NextKeyMarker><NextVersionIdMarker>v</NextVersionIdMarker>"));
    } else if request.has_query("list-type") {
        x.push_str(&format!("<NextContinuationToken>{last}</NextContinuationToken>"));
    } else {
        x.push_str(&format!("<NextMarker>{last}</NextMarker>"));
    }
}

fn append_entry(x: &mut String, k: &str, stored: Option<&Stored>, versions: bool) {
    match stored {
        Some(stored) => {
            let tag = if versions { "Version" } else { "Contents" };
            x.push_str(&format!(
                "<{tag}><Key>{k}</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;{etag}&quot;</ETag><Size>{size}</Size><StorageClass>STANDARD</StorageClass><VersionId>v1</VersionId><IsLatest>true</IsLatest></{tag}>",
                etag = md5_hex(&stored.data),
                size = stored.data.len()
            ));
        }
        None => x.push_str(&format!("<CommonPrefixes><Prefix>{k}</Prefix></CommonPrefixes>")),
    }
}

fn list(state: &State, request: &Req, bucket: &str) -> Resp {
    let prefix = request.query_value("prefix").unwrap_or("");
    let delimiter = request.query_value("delimiter").unwrap_or("");
    let after = request.query_value("continuation-token").or(request.query_value("start-after")).or(request.query_value("marker")).unwrap_or("").to_string();
    let max = request.query_value("max-keys").and_then(|raw_max| raw_max.parse().ok()).unwrap_or(state.page_size).min(state.page_size);
    let bprefix = format!("{bucket}/");
    let mut entries = collect_entries(state, &bprefix, prefix, delimiter);
    entries.retain(|(k, _)| k.as_str() > after.as_str());
    let truncated = entries.len() > max;
    entries.truncate(max);
    let versions = request.has_query("versions");
    let mut x = String::from("<ListBucketResult><Name>b</Name><EncodingType>url</EncodingType>");
    x.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated {
        append_next_marker(&mut x, request, &entries.last().unwrap().0);
    }
    for (k, stored) in &entries {
        append_entry(&mut x, k, *stored, versions);
    }
    x.push_str("</ListBucketResult>");
    Resp::xml(200, &x)
}
