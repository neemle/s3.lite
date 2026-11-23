use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::request::Request;
use crate::memory_s3::stored_version::StoredVersion;
use crate::memory_s3::bucket::Bucket;
use crate::memory_s3::state::State;
use crate::memory_s3::read_upload::store_version;
use crate::memory_s3::decode_percent::{decode_chunked, http_date, iso_date, parse_range, percent_decode, percent_encode};
use crate::memory_s3::reply::Reply;

fn find_version<'a>(state: &'a State, bucket: &str, key: &str, version_id: Option<&str>) -> Option<&'a StoredVersion> {
    let versions = state.buckets.get(bucket)?.objects.get(key)?;
    match version_id {
        Some(wanted) => versions.iter().find(|version| version.version_id == wanted || (wanted == "null" && version.version_id.is_empty())),
        None => versions.first(),
    }
}

/// The bytes a read returns before its range applies: the whole object, or the part the part number names.
fn selected_data(request: &Request, version: &StoredVersion) -> Result<Vec<u8>, Reply> {
    let Some(number) = request.query_value("partNumber").and_then(|number| number.parse::<usize>().ok()) else {
        return Ok(version.data());
    };
    version.parts.get(number.wrapping_sub(1)).cloned().ok_or_else(|| Reply::error(416, "InvalidPart", "the part does not exist"))
}

/// The reply of a successful read of the version, without its body.
fn version_reply(version: &StoredVersion, etag: &str) -> Reply {
    let mut reply = Reply::new(200)
        .header("ETag", &format!("\"{etag}\""))
        .header("Content-Type", &version.content_type)
        .header("Last-Modified", &http_date(version.modified_unix));
    if !version.version_id.is_empty() {
        reply = reply.header("x-amz-version-id", &version.version_id);
    }
    for (name, value) in &version.headers {
        reply = reply.header(name, value);
    }
    if !version.tags.is_empty() {
        reply = reply.header("x-amz-tagging-count", &version.tags.split('&').count().to_string());
    }
    reply
}

/// Applies the range of the request to the data: the partial reply and its body, or the refusal of an unsatisfiable range.
fn ranged(request: &Request, mut reply: Reply, data: Vec<u8>) -> Result<(Reply, Vec<u8>), Reply> {
    let Some(range) = request.header("range") else {
        return Ok((reply, data));
    };
    let Some((start, end)) = parse_range(range, data.len()) else {
        return Err(Reply::error(416, "InvalidRange", "The requested range is not satisfiable"));
    };
    reply.status = 206;
    reply = reply.header("Content-Range", &format!("bytes {start}-{end}/{}", data.len()));
    Ok((reply, data[start..=end].to_vec()))
}

pub(super) fn get_object(state: &State, request: &Request, bucket: &str, key: &str) -> Reply {
    let head = request.method == "HEAD";
    let missing = || if head { Reply::new(404) } else { Reply::error(404, "NoSuchKey", "The specified key does not exist.") };
    let Some(version) = find_version(state, bucket, key, request.query_value("versionId")) else {
        return missing();
    };
    if version.delete_marker {
        if request.has_query("versionId") {
            return Reply::error(405, "MethodNotAllowed", "The specified method is not allowed against this resource.").header("x-amz-delete-marker", "true");
        }
        return missing().header("x-amz-delete-marker", "true");
    }
    let etag = version.etag();
    if let Some(wanted) = request.header("if-match")
        && wanted.trim_matches('"') != etag
    {
        return Reply::error(412, "PreconditionFailed", "At least one of the pre-conditions you specified did not hold");
    }
    let data = match selected_data(request, version) {
        Ok(data) => data,
        Err(refusal) => return refusal,
    };
    let (mut reply, body) = match ranged(request, version_reply(version, &etag), data) {
        Ok(done) => done,
        Err(refusal) => return refusal,
    };
    if head {
        reply.announce = Some(body.len());
        return reply;
    }
    reply.body(body)
}

pub(super) fn get_tagging(state: &State, request: &Request, bucket: &str, key: &str) -> Reply {
    let Some(version) = find_version(state, bucket, key, request.query_value("versionId")) else {
        return Reply::error(404, "NoSuchKey", "The specified key does not exist.");
    };
    let mut document = String::from("<Tagging xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><TagSet>");
    for pair in version.tags.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        document.push_str(&format!("<Tag><Key>{}</Key><Value>{}</Value></Tag>", percent_decode(name), percent_decode(value)));
    }
    document.push_str("</TagSet></Tagging>");
    Reply::xml(200, &document)
}

pub(super) fn delete_object(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    let versioned = state.buckets[bucket].versioned;
    state.next_id += 1;
    let marker_id = format!("version-{}", state.next_id);
    let found = state.buckets.get_mut(bucket).expect("bucket");
    match request.query_value("versionId") {
        Some(version_id) if request.header("x-minio-source-deletemarker") == Some("true") => {
            let marker = StoredVersion { version_id: version_id.to_string(), delete_marker: true, modified_unix: 1_700_000_000, ..Default::default() };
            store_version(found, key, marker);
            Reply::new(204).header("x-amz-delete-marker", "true").header("x-amz-version-id", version_id)
        }
        Some(version_id) => {
            if let Some(versions) = found.objects.get_mut(key) {
                versions.retain(|version| version.version_id != version_id);
                if versions.is_empty() {
                    found.objects.remove(key);
                }
            }
            Reply::new(204)
        }
        None if versioned => {
            let marker = StoredVersion { version_id: marker_id.clone(), delete_marker: true, modified_unix: 1_700_000_000, ..Default::default() };
            store_version(found, key, marker);
            Reply::new(204).header("x-amz-delete-marker", "true").header("x-amz-version-id", &marker_id)
        }
        None => {
            found.objects.remove(key);
            Reply::new(204)
        }
    }
}

/// The keys of the bucket a listing of the prefix shows: objects, and the common prefixes the delimiter folds the rest into.
fn listed_entries<'a>(found: &'a Bucket, prefix: &str, delimiter: &str) -> Vec<(String, Option<&'a StoredVersion>)> {
    let mut entries: Vec<(String, Option<&StoredVersion>)> = Vec::new();
    for (key, versions) in &found.objects {
        let Some(latest) = versions.first() else { continue };
        if !key.starts_with(prefix) || latest.delete_marker {
            continue;
        }
        if !delimiter.is_empty()
            && let Some(position) = key[prefix.len()..].find(delimiter)
        {
            let common = key[..prefix.len() + position + delimiter.len()].to_string();
            if entries.last().is_none_or(|(last, _)| *last != common) {
                entries.push((common, None));
            }
            continue;
        }
        entries.push((key.clone(), Some(latest)));
    }
    entries
}

pub(super) fn list_objects(state: &State, request: &Request, bucket: &str) -> Reply {
    let with_metadata = request.query_value("metadata") == Some("true");
    let prefix = request.query_value("prefix").unwrap_or("");
    let delimiter = request.query_value("delimiter").unwrap_or("");
    let after = request.query_value("continuation-token").unwrap_or("");
    let found = &state.buckets[bucket];
    let mut entries = listed_entries(found, prefix, delimiter);
    entries.retain(|(key, _)| after.is_empty() || key.as_str() > after);
    let truncated = entries.len() > state.page_size;
    entries.truncate(state.page_size);
    let mut document = String::from("<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>bucket</Name><EncodingType>url</EncodingType>");
    document.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated && let Some((last, _)) = entries.last() {
        document.push_str(&format!("<NextContinuationToken>{last}</NextContinuationToken>"));
    }
    for (key, version) in &entries {
        match version {
            Some(version) => document.push_str(&entry_xml("Contents", key, version, (false, with_metadata))),
            None => document.push_str(&format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", percent_encode(key))),
        }
    }
    document.push_str("</ListBucketResult>");
    Reply::xml(200, &document)
}

/// Every version of every key with the prefix; the flag tells the latest version of its key.
fn version_entries<'a>(found: &'a Bucket, prefix: &str) -> Vec<(&'a String, &'a StoredVersion, bool)> {
    let mut entries: Vec<(&String, &StoredVersion, bool)> = Vec::new();
    for (key, versions) in &found.objects {
        if !key.starts_with(prefix) {
            continue;
        }
        for (index, version) in versions.iter().enumerate() {
            entries.push((key, version, index == 0));
        }
    }
    entries
}

pub(super) fn list_versions(state: &State, request: &Request, bucket: &str) -> Reply {
    let with_metadata = request.query_value("metadata") == Some("true");
    let prefix = request.query_value("prefix").unwrap_or("");
    let key_marker = request.query_value("key-marker").unwrap_or("");
    let version_marker = request.query_value("version-id-marker").unwrap_or("");
    let found = &state.buckets[bucket];
    let mut entries = version_entries(found, prefix);
    if !key_marker.is_empty() {
        let resume = entries.iter().position(|(key, version, _)| key.as_str() == key_marker && version.version_id == version_marker).map_or(0, |position| position + 1);
        entries.drain(..resume);
    }
    let truncated = entries.len() > state.page_size;
    entries.truncate(state.page_size);
    let mut document = String::from("<ListVersionsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>bucket</Name><EncodingType>url</EncodingType>");
    document.push_str(&format!("<IsTruncated>{truncated}</IsTruncated>"));
    if truncated && let Some((key, version, _)) = entries.last() {
        document.push_str(&format!("<NextKeyMarker>{}</NextKeyMarker><NextVersionIdMarker>{}</NextVersionIdMarker>", percent_encode(key), version.version_id));
    }
    for (key, version, is_latest) in &entries {
        let tag = if version.delete_marker { "DeleteMarker" } else { "Version" };
        document.push_str(&entry_xml(tag, key, version, (*is_latest, with_metadata)));
    }
    document.push_str("</ListVersionsResult>");
    Reply::xml(200, &document)
}

/// An entry of a listing; `listing` is whether it is the latest version and whether the user metadata is asked for.
fn entry_xml(tag: &str, key: &str, version: &StoredVersion, listing: (bool, bool)) -> String {
    let (is_latest, with_metadata) = listing;
    let user_metadata = if with_metadata && !version.delete_marker {
        let mut document = String::from("<UserMetadata>");
        for (name, value) in version.headers.iter().chain(std::iter::once(&("content-type".to_string(), version.content_type.clone()))) {
            let canonical: Vec<String> = name.split('-').map(|word| word[..1].to_ascii_uppercase() + &word[1..]).collect();
            document.push_str(&format!("<{0}>{1}</{0}>", canonical.join("-"), value));
        }
        document.push_str("</UserMetadata>");
        document
    } else {
        String::new()
    };
    format!(
        "<{tag}><Key>{key}</Key><LastModified>{modified}</LastModified><ETag>&quot;{etag}&quot;</ETag><Size>{size}</Size><StorageClass>STANDARD</StorageClass><VersionId>{version_id}</VersionId><IsLatest>{is_latest}</IsLatest>{user_metadata}</{tag}>",
        key = percent_encode(key),
        modified = iso_date(version.modified_unix),
        etag = version.etag(),
        size = version.data().len(),
        version_id = version.version_id,
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// helpers

/// The payload of a PUT: an aws-chunked body is decoded.
pub(super) fn payload(request: &Request) -> Vec<u8> {
    let chunked = request.header("content-encoding").is_some_and(|value| value.contains("aws-chunked")) || request.header("x-amz-decoded-content-length").is_some();
    if chunked { decode_chunked(&request.body) } else { request.body.clone() }
}
