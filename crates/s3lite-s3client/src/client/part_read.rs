use crate::prelude::Result;
use crate::request::{
    ReqMeta, err_invalid_argument, err_unexpected_eof, read_some,
};
use crate::xml;
use crate::types::{
    ABS_MIN_PART_SIZE,
    CompletePart, ErrorResponse, ListObjectsOptions, MAX_MULTIPART_PUT_OBJECT_SIZE,
    MAX_PARTS_COUNT, MIN_PART_SIZE, ObjectInfo,
};
use crate::xml::{XML_HEADER, el};
use crate::client::constants::S3_NAMESPACE;
use crate::client::meta_part::{decode_if, parse_list_entry};
use crate::client::list_cursor::ListCursor;

/// An entry of a versions listing; other elements are not entries.
pub(super) fn version_entry(n: &xml::Node, decode: bool) -> Option<ObjectInfo> {
    match n.name.as_str() {
        "Version" => Some(parse_list_entry(n, decode)),
        "DeleteMarker" => Some(ObjectInfo { is_delete_marker: true, ..parse_list_entry(n, decode) }),
        "CommonPrefixes" => Some(ObjectInfo { key: decode_if(decode, n.text_of("Prefix")), ..Default::default() }),
        _ => None,
    }
}

/// The GET of the next listing page: versions, V1 or V2 query, depending on the options.
pub(super) fn list_request(bucket: &str, options: &ListObjectsOptions, cursor: &ListCursor) -> ReqMeta {
    let delimiter = if options.recursive { "" } else { "/" };
    let metadata = ReqMeta::new(bucket, "");
    if options.with_versions {
        metadata.query("versions", "")
            .query("prefix", &options.prefix)
            .query("delimiter", delimiter)
            .query("encoding-type", "url")
            .query_if(options.with_metadata, "metadata", "true")
            .query_if(cursor.key_marker != "", "key-marker", &cursor.key_marker)
            .query_if(cursor.version_marker != "", "version-id-marker", &cursor.version_marker)
    } else {
        metadata.query("list-type", "2")
            .query("prefix", &options.prefix)
            .query("delimiter", delimiter)
            .query("encoding-type", "url")
            .query("fetch-owner", "true")
            .query_if(options.with_metadata, "metadata", "true")
            .query_if(cursor.token != "", "continuation-token", &cursor.token)
    }
}

/// The CompleteMultipartUpload document: the parts in part number order with their checksums.
pub(super) fn complete_upload_body(parts: &[CompletePart]) -> String {
    let mut sorted: Vec<&CompletePart> = parts.iter().collect();
    sorted.sort_by_key(|part| part.part_number);
    let mut body = format!("{XML_HEADER}<CompleteMultipartUpload xmlns=\"{S3_NAMESPACE}\">");
    for part in sorted {
        body.push_str(&complete_part_xml(part));
    }
    body.push_str("</CompleteMultipartUpload>");
    body
}

fn complete_part_xml(part: &CompletePart) -> String {
    let mut x = format!("<Part>{}{}", el("PartNumber", &part.part_number.to_string()), el("ETag", &part.e_tag));
    for (name, value) in [("ChecksumCRC32", &part.checksum_crc32), ("ChecksumCRC32C", &part.checksum_crc32_c), ("ChecksumSHA1", &part.checksum_sha1), ("ChecksumSHA256", &part.checksum_sha256), ("ChecksumCRC64NVME", &part.checksum_crc64_nvme)] {
        if value != "" {
            x.push_str(&el(name, value));
        }
    }
    x.push_str("</Part>");
    x
}

/// Amazon S3 rejects the KMS key id header on CompleteMultipartUpload (it is only valid on initiate).
pub(crate) fn drop_kms_key_for_amazon(host: &str, headers: &mut Vec<(String, String)>) {
    if super::super::pkg::s3utils::is_amazon_endpoint(host) {
        headers.retain(|(k, _)| !k.eq_ignore_ascii_case(super::super::pkg::encrypt::SSE_KMS_KEY_ID));
    }
}

/// A multipart upload has at most `maxPartsCount` parts.
pub(crate) fn check_part_number(part_number: i32) -> Result<()> {
    if part_number > MAX_PARTS_COUNT as i32 {
        return Err(err_invalid_argument("Too many parts for the multipart upload"));
    }
    Ok(())
}

/// optimalPartInfo: (total parts, part size, last part size) for a known object size.
pub(crate) fn optimal_part_info(object_size: i64, configured_part_size: u64) -> Result<(i32, i64, i64)> {
    if object_size > MAX_MULTIPART_PUT_OBJECT_SIZE {
        return Err(anyhow::Error::new(ErrorResponse {
            status_code: 400,
            code: "EntityTooLarge".into(),
            message: format!("Your proposed upload size {object_size} exceeds the maximum allowed object size {MAX_MULTIPART_PUT_OBJECT_SIZE} for single PUT operation."),
            ..Default::default()
        }));
    }
    let part_size: i64;
    if configured_part_size > 0 {
        let ps = configured_part_size as i64;
        if ps > object_size {
            // single part
            return Ok((1, object_size, object_size));
        }
        if object_size > ps * MAX_PARTS_COUNT {
            return Err(err_invalid_argument(&format!("Part size {ps} is too small for object size {object_size} (max {MAX_PARTS_COUNT} parts)")));
        }
        part_size = ps;
    } else {
        let min_part_size = (object_size as f64 / MAX_PARTS_COUNT as f64).ceil();
        part_size = ((min_part_size / MIN_PART_SIZE as f64).ceil() * MIN_PART_SIZE as f64) as i64;
    }
    let part_size = std::cmp::max(part_size, ABS_MIN_PART_SIZE);
    let total = ((object_size as f64) / (part_size as f64)).ceil() as i64;
    let last = object_size - (total - 1) * part_size;
    Ok((total as i32, part_size, last))
}

/// Reads to EOF.
pub(in super::super) async fn read_to_end<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, out: &mut Vec<u8>) -> Result<()> {
    let mut chunk = vec![0u8; 256 * 1024];
    loop {
        let n = read_some(&mut *reader, &mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

/// Reads exactly `size` bytes (or to EOF when `size < 0`).
pub(super) async fn read_exact<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, size: i64, bucket: &str, object: &str) -> Result<Vec<u8>> {
    if size < 0 {
        let mut buffer = Vec::new();
        read_to_end(reader, &mut buffer).await?;
        return Ok(buffer);
    }
    let (buffer, _eof) = read_up_to(reader, size as usize).await?;
    if (buffer.len() as i64) != size {
        return Err(anyhow::Error::new(err_unexpected_eof(buffer.len() as i64, size, bucket, object)));
    }
    Ok(buffer)
}

/// Reads up to `max` bytes; the flag tells whether EOF was reached.
pub(super) async fn read_up_to<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, max: usize) -> Result<(Vec<u8>, bool)> {
    let mut buffer = Vec::new();
    let mut chunk = vec![0u8; std::cmp::min(max, 1 << 20).max(1)];
    while buffer.len() < max {
        let want = std::cmp::min(chunk.len(), max - buffer.len());
        let n = read_some(&mut *reader, &mut chunk[..want]).await?;
        if n == 0 {
            return Ok((buffer, true));
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
    Ok((buffer, false))
}
