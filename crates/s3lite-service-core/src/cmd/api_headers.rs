#![warn(unused_must_use)]
use super::*;
use crate::cmd::AppState;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use anyhow::Result;
use crate::cmd::SRV_STORE_NAME;
use serde::Serialize;
use crate::cmd::USER_METADATA_KEY_PREFIXES;
use s3lite_types::reloc::replication::equals;
use crate::cmd::filter_storage_class;
use crate::cmd::part_number_to_range_spec;
use crate::cmd::strings_has_prefix_fold;
use s3lite_time::Timestamp;

use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use s3lite_s3client::pkg::tags;
use crate::cmd::mime_words::{B_ENCODING, Q_ENCODING};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

// Returns a hexadecimal representation of time at the
// time response is sent to the client.
pub fn must_get_request_id(time: Timestamp) -> String {
    format!("{:X}", time.timestamp_nanos_opt().unwrap_or(0))
}

// Write http common headers
pub fn set_common_headers(headers: &mut ::http::HeaderMap, region: &str) {
    // Set the "Server" http header.
    xhttp::hdr::set(headers, xhttp::SERVER_INFO, SRV_STORE_NAME);

    // Set `x-amz-bucket-region` only if region is set on the server
    // by default s3.lite uses an empty region.
    if region != "" {
        xhttp::hdr::set(headers, xhttp::AMZ_BUCKET_REGION, region);
    }
    xhttp::hdr::set(headers, xhttp::ACCEPT_RANGES, "bytes");

    // Remove sensitive information
    crypto::remove_sensitive_headers(headers);
}



// Encodes the response headers into JSON format.
pub fn encode_response_json<T: Serialize>(response: &T) -> Vec<u8> {
    let mut bytes_buffer: Vec<u8> = Vec::new();
    let _ = serde_json::to_writer(&mut bytes_buffer, response);
    bytes_buffer.push(b'\n'); // json.Encoder.Encode appends newline
    bytes_buffer
}

// Write parts count
pub fn set_parts_count_headers(headers: &mut ::http::HeaderMap, obj_info: &ObjectInfo) {
    if obj_info.e_tag.contains("-") && obj_info.parts.len() > 0 {
        xhttp::hdr::set(headers, xhttp::AMZ_MP_PARTS_COUNT, &obj_info.parts.len().to_string());
    }
}

/// What the object headers read besides the object: the process state (site region, lifecycle system, Veeam switch)
/// and the request context (the client the reply goes to).
#[derive(Clone, Copy)]
pub struct HeaderEnv<'a> {
    pub app: &'a AppState,
    pub ctx: &'a Ctx,
}

// The headers of one object's reply: the writer owns the header map while the reply is built and reads the object and the
// request options it describes.
struct ObjectHeaderWriter<'a> {
    headers: &'a mut ::http::HeaderMap,
    obj_info: &'a ObjectInfo,
    options: &'a ObjectOptions,
}

impl ObjectHeaderWriter<'_> {
    // Last modified time, ETag and the content descriptors.
    fn set_entity_headers(&mut self) {
        let obj_info = self.obj_info;
        xhttp::hdr::set(self.headers, xhttp::LAST_MODIFIED, &obj_info.mod_time.to_http_date());
        if obj_info.e_tag != "" {
            xhttp::hdr::set(self.headers, xhttp::E_TAG, &format!("\"{}\"", obj_info.e_tag));
        }
        if obj_info.content_type != "" {
            xhttp::hdr::set(self.headers, xhttp::CONTENT_TYPE, &obj_info.content_type);
        }
        if obj_info.content_encoding != "" {
            xhttp::hdr::set(self.headers, xhttp::CONTENT_ENCODING, &obj_info.content_encoding);
        }
        if !obj_info.expires.is_zero() {
            xhttp::hdr::set(self.headers, xhttp::EXPIRES, &obj_info.expires.to_http_date());
        }
    }

    // Both the count and the optional values require permission to read tags.
    fn set_tag_headers(&mut self) {
        if !(self.options.tagging_count && self.obj_info.user_tags.len() > 0) {
            return;
        }
        let Some(tags) = tags::parse_object_tags(&self.obj_info.user_tags).ok().filter(|tags| tags.count() > 0) else {
            return;
        };
        xhttp::hdr::set(self.headers, xhttp::AMZ_TAG_COUNT, &tags.count().to_string());
        if self.options.tagging {
            // This is s3.lite only extension to return back tags along with the count.
            xhttp::hdr::set(self.headers, xhttp::AMZ_OBJECT_TAGGING, &self.obj_info.user_tags);
        }
    }

    // Set all other user defined metadata.
    fn set_user_defined_headers(&mut self) {
        for (name, value) in user_defined_headers(s3lite_kernel::domain::kernel::vendor::active(), self.obj_info.user_defined.iter()) {
            xhttp::hdr::set(self.headers, &name, &value);
        }
    }

    // The content length and, for a ranged reply, the content range.
    fn set_range_headers(&mut self, range_spec: Option<HTTPRangeSpec>) -> Result<()> {
        let total_object_size = self.obj_info.get_actual_size()?;
        let mut range_spec = range_spec;
        if range_spec.is_none() && self.options.part_number > 0 {
            range_spec = part_number_to_range_spec(self.obj_info, self.options.part_number)?;
        }

        // For providing ranged content
        let (start, range_len) = range_spec.get_offset_length(total_object_size)?;

        // Set content length.
        xhttp::hdr::set(self.headers, xhttp::CONTENT_LENGTH, &range_len.to_string());
        if range_spec.is_some() {
            let content_range = format!("bytes {}-{}/{}", start, start + range_len - 1, total_object_size);
            xhttp::hdr::set(self.headers, xhttp::CONTENT_RANGE, &content_range);
        }
        Ok(())
    }

    // Version, replication status, storage class of a transitioned object, lifecycle prediction and compression.
    async fn set_state_headers(&mut self, env: &HeaderEnv<'_>) {
        let obj_info = self.obj_info;
        // Set the relevant version ID as part of the response header.
        if obj_info.version_id != "" && obj_info.version_id != NULL_VERSION_ID {
            xhttp::hdr::set(self.headers, xhttp::AMZ_VERSION_ID, &obj_info.version_id);
        }

        if obj_info.replication_status.string() != "" {
            xhttp::hdr::set(self.headers, xhttp::AMZ_BUCKET_REPLICATION_STATUS, &obj_info.replication_status.string());
        }

        if obj_info.is_remote() {
            // Check if object is being restored. For more information on x-amz-restore header see
            // https://docs.aws.amazon.com/AmazonS3/latest/API/API_HeadObject.html#API_HeadObject_ResponseSyntax
            xhttp::hdr::set(self.headers, xhttp::AMZ_STORAGE_CLASS, &filter_storage_class(&env.app.life, env.ctx, &obj_info.transitioned_object.tier));
        }

        if let Ok(lifecycle) = env.app.ilm.lifecycle_sys.get_value(&obj_info.bucket).await {
            lifecycle.set_prediction_headers(self.headers, &obj_info.to_lifecycle_opts());
        }

        if let Some(compression) = obj_info.user_defined.get(&format!("{}compression", RESERVED_METADATA_PREFIX)) {
            let algorithm = compression.rsplit('/').next().unwrap_or(compression);
            xhttp::hdr::set(self.headers, xhttp::SRV_COMPRESSED, algorithm);
        }
    }
}

/// The reply headers of the user-defined metadata entries on the volume of a server that runs with `vendor`. Two entries that ask for
/// one header (the letter cases of one key: header names have none) are sent in the order of their keys, so the smallest key
/// answers in every reply, not the one a hash map happens to give last. An entry a collision left in the spelling of the
/// volume (`x-<name>-meta-*` beside the `x-s3lite-meta-*` that has the name) is stored, not sent: the reply has the product's
/// spelling only.
pub(crate) fn user_defined_headers<'a>(vendor: &s3lite_kernel::domain::kernel::vendor::Vendor, entries: impl Iterator<Item = (&'a String, &'a String)>) -> Vec<(String, String)> {
    let mut entries: Vec<_> = entries.filter(|(key, _)| !MetaPrefix::S3lite.changes_in(vendor, key)).collect();
    entries.sort();
    let mut sent = std::collections::HashSet::new();
    let headers = entries.into_iter().filter_map(|(key, value)| user_defined_header(key, value));
    headers.filter(|(name, _)| sent.insert(name.to_ascii_lowercase())).collect()
}

// The reply header a user-defined metadata entry becomes (name, value), none when the entry is not sent to the client.
pub(crate) fn user_defined_header(key: &str, value: &str) -> Option<(String, String)> {
    // Empty values for object lock and retention can be skipped.
    if value == "" && equals(key, &[xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE]) {
        return None;
    }

    // Do not need to send any internal metadata values to client.
    if has_internal_prefix(key) || s3lite_types::reloc::legacy_reset_status::is_legacy_reset_status_key(s3lite_kernel::domain::kernel::vendor::active(), key) {
        return None;
    }

    // Tag count and tag values are gated by opts.TaggingCount / opts.Tagging.
    if equals(key, &[xhttp::AMZ_TAG_COUNT, xhttp::AMZ_OBJECT_TAGGING]) {
        return None;
    }

    // https://github.com/google/security-research/security/advisories/GHSA-76wf-9vgp-pj7w
    if equals(key, &[xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5]) {
        return None;
    }

    let is_user_metadata = USER_METADATA_KEY_PREFIXES.iter().any(|prefix| strings_has_prefix_fold(key, prefix));
    if !is_user_metadata {
        return Some((key.to_string(), value.to_string()));
    }
    Some((key.to_lowercase(), mime_encode_metadata_value(value)))
}

// check the doc https://docs.aws.amazon.com/AmazonS3/latest/userguide/UsingMetadata.html
// For metadata values like "ö", "ÄMÄZÕÑ S3", and "öha, das sollte eigentlich
// funktionieren", tested against a real AWS S3 bucket, S3 may encode incorrectly. For
// example, "ö" was encoded as =?UTF-8?B?w4PCtg==?=, producing invalid UTF-8 instead
// of =?UTF-8?B?w7Y=?=. This mirrors errors like the ä½ in another string.
//
// S3 uses B-encoding (Base64) for non-ASCII-heavy metadata and Q-encoding
// (quoted-printable) for mostly ASCII strings. Long strings are split at word
// boundaries to fit RFC 2047's 75-character limit, ensuring HTTP parser
// compatibility.
//
// However, this splitting increases header size and can introduce errors, unlike the reference's mime package in
// s3.lite, which correctly encodes strings with fixed B/Q encodings, avoiding S3's heuristic-driven issues.
//
// For s3.lite developers, decode S3 metadata with mime.WordDecoder, validate outputs, report encoding bugs to AWS,
// and use ASCII-only metadata to ensure reliable S3 API compatibility. `value` holds the reference string bytes:
// bytes that are not UTF-8 are escaped in the String (msgp::wire_string_from_bytes), so the encoder is given the String
// and works on the original bytes (EncodeGoStr), not on the escape characters.
fn mime_encode_metadata_value(value: &str) -> String {
    if !needs_mime_encoding(value) {
        return value.to_string();
    }
    if value.contains(|character: char| "\"#$%&'(),.:;<>@[]^`{|}~".contains(character)) {
        B_ENCODING.encode_wire_str("UTF-8", value)
    } else {
        Q_ENCODING.encode_wire_str("UTF-8", value)
    }
}

// Write object header
pub async fn set_object_headers(env: &HeaderEnv<'_>, headers: &mut ::http::HeaderMap, obj_info: ObjectInfo, range_spec: Option<HTTPRangeSpec>, options: ObjectOptions) -> Result<()> {
    // set common headers
    set_common_headers(headers, &env.app.host_ports().site.snapshot().region());

    let mut writer = ObjectHeaderWriter { headers, obj_info: &obj_info, options: &options };
    writer.set_entity_headers();
    writer.set_tag_headers();
    writer.set_user_defined_headers();
    writer.set_range_headers(range_spec)?;
    writer.set_state_headers(env).await;
    Ok(())
}

// needsEncoding reports whether s contains any bytes that need to be encoded.
// see mime.needsEncoding
pub fn needs_mime_encoding(text: &str) -> bool {
    text.chars().any(|character| (character < ' ' || character > '~') && character != '\t')
}
