use crate::vendor_names;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::mpsc;
use crate::request::{
    ClientInner, ReqMeta, err_invalid_argument, format_rfc3339_nano, wire_time0,
    header_str, new_http_client, parse_iso_time, percent_decode,
    resp_to_error, to_object_info, trim_etag,
};
use crate::{signer, xml};
use crate::types::{
    ClientOptions, CommonPrefix,
    CompletePart, CopySrcOptions, ErrorResponse,
    IntoOptions, ListBucketV2Result, ObjectInfo, ObjectPart, PutObjectOptions,
    PutObjectPartOptions, RemoveObjectOptions, URL,
    encode_user_tags,
};
use crate::client::Client;
use crate::client::ObjectRef;
use crate::client::UploadRef;
use crate::client::Core;

/// New - instantiate s3.lite client Client, adds automatic verification of signature.
pub fn new<O: IntoOptions>(endpoint: &str, options: O) -> Result<Client> {
    new_with(endpoint, options.into_options(), new_http_client())
}

/// The client of an endpoint whose HTTP stack `http` is already built (or failed to build).
pub(crate) fn new_with(endpoint: &str, options: ClientOptions, http: Result<reqwest::Client>) -> Result<Client> {
    if endpoint.trim() == "" {
        return Err(anyhow::Error::new(ErrorResponse {
            status_code: 400,
            code: "InvalidEndpoint".to_string(),
            message: "Endpoint url cannot be empty".to_string(),
            ..Default::default()
        }));
    }
    Ok(client_of(endpoint, options, http?))
}

/// The client of an endpoint the caller knows is not empty (a host that was parsed from a URL, say): there is no error to
/// return, because an empty endpoint is the only one `new` refuses and the HTTP stack builds on any host that runs.
pub fn new_for_known_endpoint<O: IntoOptions>(endpoint: &str, options: O) -> Client {
    client_of(endpoint, options.into_options(), new_http_client().unwrap_or_default())
}

/// The client of an endpoint over the HTTP stack `http`; the endpoint may carry a scheme, otherwise it comes from `options.secure`.
fn client_of(endpoint: &str, options: ClientOptions, http: reqwest::Client) -> Client {
    let (scheme, host) = match endpoint.split_once("://") {
        Some((scheme, host)) => (scheme.to_string(), host.trim_end_matches('/').to_string()),
        None => (if options.secure { "https".to_string() } else { "http".to_string() }, endpoint.trim_end_matches('/').to_string()),
    };
    let (host, path) = match host.split_once('/') {
        Some((host, path)) => (host.to_string(), format!("/{path}")),
        None => (host, String::new()),
    };
    let endpoint_url = URL { scheme, host, path, raw_query: String::new() };
    Client { inner: Arc::new(ClientInner::new(endpoint_url, options, http)) }
}

/// The outcome of a HEAD: the object, or the partial information and the error of a failed response.
pub(super) async fn partial_stat(dest: ObjectRef<'_>, version_id: &str, resp: reqwest::Response) -> (ObjectInfo, Option<anyhow::Error>) {
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    if status == 200 || status == 206 {
        return match to_object_info(dest.bucket_name, dest.object_name, &headers) {
            Ok(i) => (i, None),
            Err(error) => (ObjectInfo::default(), Some(error)),
        };
    }
    let delete_marker = header_str(&headers, "x-amz-delete-marker") == "true";
    let partial = ObjectInfo { version_id: header_str(&headers, "x-amz-version-id"), is_delete_marker: delete_marker, replication_ready: header_str(&headers, vendor_names::REPLICATION_READY.get()) == "true", ..Default::default() };
    let body = resp.bytes().await.unwrap_or_default();
    if status == 405 && version_id != "" && delete_marker {
        let er = ErrorResponse { status_code: 405, code: "MethodNotAllowed".into(), message: "The specified method is not allowed against this resource.".into(), bucket_name: dest.bucket_name.to_string(), key: dest.object_name.to_string(), ..Default::default() };
        return (partial, Some(anyhow::Error::new(er)));
    }
    (partial, Some(anyhow::Error::new(resp_to_error(status, &headers, &body, dest.bucket_name, dest.object_name))))
}

/// The DELETE request of an object (version), with the replication headers of the internal options.
pub(super) fn remove_meta(bucket_name: &str, object_name: &str, options: &RemoveObjectOptions) -> ReqMeta {
    let i = &options.internal;
    ReqMeta::new(bucket_name, object_name)
        .query_if(options.version_id != "", "versionId", &options.version_id)
        .header_if(options.force_delete, vendor_names::FORCE_DELETE.get(), "true")
        .header_if(i.replication_delete_marker, vendor_names::SOURCE_DELETE_MARKER.get(), "true")
        .header_if(!i.replication_m_time.is_zero(), vendor_names::SOURCE_MTIME.get(), &format_rfc3339_nano(&i.replication_m_time))
        .header_if(i.replication_status.0 != "", "X-Amz-Replication-Status", &i.replication_status.0)
        .header_if(i.replication_request, vendor_names::SOURCE_REPLICATION_REQUEST.get(), "true")
        .header_if(i.replication_validity_check, vendor_names::SOURCE_REPLICATION_CHECK.get(), "true")
}

/// The `?tagging` request of an object (version); `proxyRequest` marks a replication proxy request.
pub(super) fn tagging_meta(bucket_name: &str, object_name: &str, version_id: &str, proxy_request: &str) -> ReqMeta {
    ReqMeta::new(bucket_name, object_name)
        .query("tagging", "")
        .query_if(version_id != "", "versionId", version_id)
        .header_if(proxy_request != "", vendor_names::SOURCE_PROXY_REQUEST.get(), proxy_request)
}

/// NewCore - Returns new initialized a Core client, this CoreClient should be
/// only used under special conditions such as need to access lower primitives
/// and being able to use them to write your own wrappers.
pub fn new_core<O: IntoOptions>(endpoint: &str, options: O) -> Result<Core> {
    let client = new(endpoint, options)?;
    Ok(Core { client })
}

/// A part number is positive and the upload id is not empty.
pub(super) fn check_part_args(upload_id: &str, part_id: i32) -> Result<()> {
    if part_id <= 0 {
        return Err(err_invalid_argument("Part number cannot be negative or equal to zero."));
    }
    if upload_id == "" {
        return Err(err_invalid_argument("UploadID cannot be empty."));
    }
    Ok(())
}

/// The metadata map as request headers, in key order.
fn sorted_headers(mut meta: ReqMeta, metadata: &HashMap<String, String>) -> ReqMeta {
    let mut keys: Vec<&String> = metadata.keys().collect();
    keys.sort();
    for k in keys {
        meta = meta.header(k, &metadata[k]);
    }
    meta
}

/// The error an S3 server reports inside a 200 response (`<Error>` document).
pub(super) fn error_document(root: &xml::Node, bucket: &str, key: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { code: root.text_of("Code"), message: root.text_of("Message"), bucket_name: bucket.to_string(), key: key.to_string(), status_code: 200, ..Default::default() })
}

/// The PUT of a part: part number, upload id, encryption, custom headers and digests of the options.
pub(super) fn part_request_meta(up: UploadRef<'_>, part_id: i32, options: &PutObjectPartOptions) -> ReqMeta {
    let mut metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name).query("partNumber", &part_id.to_string()).query("uploadId", up.upload_id).with_sse(&options.sse);
    for (k, vs) in options.custom_header.iter() {
        for value in vs {
            metadata.headers.push((k.clone(), value.clone()));
        }
    }
    metadata.md5 = options.md5_base64.clone();
    metadata.sha256 = options.sha256_hex.clone();
    metadata.unsigned = options.disable_content_sha256;
    metadata
}

/// The CopyObject request: user metadata, the replication headers, tags and encryption of the destination options.
pub(super) fn copy_object_meta(dest: ObjectRef<'_>, metadata: &HashMap<String, String>, dst_opts: &PutObjectOptions) -> ReqMeta {
    let i = &dst_opts.internal;
    let meta = sorted_headers(ReqMeta::new(dest.bucket_name, dest.object_name), metadata)
        .header_if(i.replication_status.0 != "", "X-Amz-Replication-Status", &i.replication_status.0)
        .header_time(vendor_names::SOURCE_MTIME.get(), &i.source_m_time)
        .header_if(i.source_e_tag != "", vendor_names::SOURCE_ETAG.get(), &i.source_e_tag)
        .header_if(i.replication_request, vendor_names::SOURCE_REPLICATION_REQUEST.get(), "true")
        .header_if(i.replication_validity_check, vendor_names::SOURCE_REPLICATION_CHECK.get(), "true")
        .header_time(vendor_names::SOURCE_LEGAL_HOLD_TIMESTAMP.get(), &i.legalhold_timestamp)
        .header_time(vendor_names::SOURCE_RETENTION_TIMESTAMP.get(), &i.retention_timestamp)
        .header_time(vendor_names::SOURCE_TAGGING_TIMESTAMP.get(), &i.tagging_timestamp)
        .header_if(!dst_opts.user_tags.is_empty(), "X-Amz-Tagging", &encode_user_tags(&dst_opts.user_tags))
        .with_sse(&dst_opts.server_side_encryption);
    meta.query_if(i.source_version_id != "", "versionId", &i.source_version_id)
}

pub(super) fn complete_part_of(part: ObjectPart) -> CompletePart {
    CompletePart { part_number: part.part_number, e_tag: part.e_tag, checksum_crc32: part.checksum_crc32, checksum_crc32_c: part.checksum_crc32_c, checksum_sha1: part.checksum_sha1, checksum_sha256: part.checksum_sha256, checksum_crc64_nvme: part.checksum_crc64_nvme }
}

pub(super) fn part_from_response(part_id: i32, size: i64, headers: &reqwest::header::HeaderMap) -> ObjectPart {
    let hv = |k: &str| headers.get(k).and_then(|value| value.to_str().ok()).unwrap_or("").to_string();
    ObjectPart {
        part_number: part_id,
        e_tag: trim_etag(&hv("etag")),
        size: size,
        checksum_crc32: hv("x-amz-checksum-crc32"),
        checksum_crc32_c: hv("x-amz-checksum-crc32c"),
        checksum_sha1: hv("x-amz-checksum-sha1"),
        checksum_sha256: hv("x-amz-checksum-sha256"),
        checksum_crc64_nvme: hv("x-amz-checksum-crc64nvme"),
        ..Default::default()
    }
}

pub(super) fn copy_source_headers(metadata: ReqMeta, src_bucket: &str, src_object: &str, options: &CopySrcOptions) -> ReqMeta {
    let mut source = signer::encode_path(&format!("{src_bucket}/{src_object}"));
    if options.version_id != "" {
        source.push_str(&format!("?versionId={}", options.version_id));
    }
    metadata.header("x-amz-copy-source", &source)
}

// ---------------------------------------------------------------------------------------------
// list parsing

fn url_unescape(text: &str) -> String {
    let replaced = text.replace('+', " ");
    percent_decode(&replaced)
}

pub(super) fn parse_list_entry(n: &xml::Node, decode: bool) -> ObjectInfo {
    let key = n.text_of("Key");
    let mut oi = ObjectInfo {
        key: if decode { url_unescape(&key) } else { key },
        e_tag: trim_etag(&n.text_of("ETag")),
        size: n.text_of("Size").trim().parse().unwrap_or(0),
        last_modified: parse_iso_time(&n.text_of("LastModified")).unwrap_or_else(wire_time0),
        storage_class: n.text_of("StorageClass"),
        version_id: n.text_of("VersionId"),
        is_latest: n.text_of("IsLatest").trim() == "true",
        ..Default::default()
    };
    if let Some(um) = n.child("UserMetadata") {
        for entry in um.children.iter() {
            oi.user_metadata.insert(entry.name.clone(), entry.text.clone());
        }
    }
    let tags = n.text_of("UserTags");
    if tags != ""
        && let Ok(tags) = super::super::pkg::tags::parse_object_tags(&tags) {
            oi.user_tags = tags.to_map();
        }
    oi.checksum_crc32 = n.text_of("ChecksumCRC32");
    oi.checksum_crc32_c = n.text_of("ChecksumCRC32C");
    oi.checksum_sha1 = n.text_of("ChecksumSHA1");
    oi.checksum_sha256 = n.text_of("ChecksumSHA256");
    oi
}

/// Decodes a url-encoded listing value when the listing says it is encoded.
pub(super) fn decode_if(decode: bool, text: String) -> String {
    if decode { url_unescape(&text) } else { text }
}

pub(in super::super) fn parse_list_result(body: &[u8], bucket: &str) -> Result<ListBucketV2Result> {
    let root = xml::parse(body).map_err(|error| anyhow!(error))?;
    if root.name == "Error" {
        return Err(error_document(&root, bucket, ""));
    }
    let decode = root.text_of("EncodingType") == "url";
    let mut res = list_result_head(&root, decode);
    for contents in root.all("Contents") {
        res.contents.push(parse_list_entry(contents, decode));
    }
    for prefix in root.all("CommonPrefixes") {
        res.common_prefixes.push(CommonPrefix { prefix: decode_if(decode, prefix.text_of("Prefix")) });
    }
    Ok(res)
}

/// The page level fields of a listing result (entries are added by the caller).
fn list_result_head(root: &xml::Node, decode: bool) -> ListBucketV2Result {
    ListBucketV2Result {
        name: root.text_of("Name"),
        prefix: decode_if(decode, root.text_of("Prefix")),
        delimiter: decode_if(decode, root.text_of("Delimiter")),
        encoding_type: root.text_of("EncodingType"),
        is_truncated: root.text_of("IsTruncated").trim() == "true",
        max_keys: root.text_of("MaxKeys").trim().parse().unwrap_or(0),
        continuation_token: root.text_of("ContinuationToken"),
        next_continuation_token: root.text_of("NextContinuationToken"),
        start_after: decode_if(decode, root.text_of("StartAfter")),
        fetch_owner: root.text_of("FetchOwner"),
        ..Default::default()
    }
}

/// Sends the entries to the listing channel; false when the receiver is gone.
pub(super) async fn send_all(sender: &mpsc::Sender<ObjectInfo>, items: Vec<ObjectInfo>) -> bool {
    for it in items {
        if sender.send(it).await.is_err() {
            return false;
        }
    }
    true
}
