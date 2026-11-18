//! PORT OF go-src/cmd/api-headers.go (277 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use crate::internal::crypto;
use crate::internal::http as xhttp;
use crate::s3_client::pkg::tags;
use super::mime_words::{B_ENCODING, Q_ENCODING};
use s3lite_ctx::Ctx;
use s3lite_xmlio as xml;

// Returns a hexadecimal representation of time at the
// time response is sent to the client.
pub fn must_get_request_id(t: Timestamp) -> String {
    format!("{:X}", t.timestamp_nanos_opt().unwrap_or(0))
}

// Write http common headers
pub fn set_common_headers(w: &mut ::http::HeaderMap, region: &str) {
    // Set the "Server" http header.
    xhttp::hdr::set(w, xhttp::SERVER_INFO, SRV_STORE_NAME);

    // Set `x-amz-bucket-region` only if region is set on the server
    // by default s3.lite uses an empty region.
    if region != "" {
        xhttp::hdr::set(w, xhttp::AMZ_BUCKET_REGION, region);
    }
    xhttp::hdr::set(w, xhttp::ACCEPT_RANGES, "bytes");

    // Remove sensitive information
    crypto::remove_sensitive_headers(w);
}

// Encodes the response headers into XML format.
pub fn encode_response<T: Serialize>(response: &T) -> Vec<u8> {
    let mut buffer: Vec<u8> = Vec::new();
    buffer.extend_from_slice(xml::HEADER.as_bytes());
    // xml.NewEncoder(&buf).Encode(response); xml::Marshal writes Go's byte form (vendor/xml/part_03_go_style.rs)
    match xml::marshal(response) {
        Ok(b) => buffer.extend_from_slice(add_stsxmlns(&String::from_utf8_lossy(&b)).as_bytes()),
        Err(error) => {
            bug_log_if(&GLOBAL_CONTEXT, error, &[]);
            return Vec::new();
        }
    }
    buffer
}

// The STS responses carry the namespace of the STS API on their root element (`xml:"https://sts.amazonaws.com/doc/2011-06-15/
// AssumeRole...Response"` in Go); serde/quick-xml cannot express that on the struct, so it is injected here for the same set of
// root elements. S3 clients refuse an STS response without it.
pub(crate) fn add_stsxmlns(text: &str) -> std::borrow::Cow<'_, str> {
    const STS_ROOTS: &[&str] = &[
        "AssumeRoleResponse", "AssumeRoleWithWebIdentityResponse", "AssumeRoleWithClientGrantsResponse",
        "AssumeRoleWithLDAPIdentityResponse", "AssumeRoleWithCertificateResponse", "AssumeRoleWithCustomTokenResponse", "ErrorResponse",
    ];
    let Some(rest) = text.strip_prefix('<') else {
        return std::borrow::Cow::Borrowed(text);
    };
    let end = rest.find(['>', ' ', '/']).unwrap_or(rest.len());
    let name = &rest[..end];
    if STS_ROOTS.contains(&name) && !rest[end..].starts_with(" xmlns") {
        return std::borrow::Cow::Owned(format!("<{} xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"{}", name, &rest[end..]));
    }
    std::borrow::Cow::Borrowed(text)
}

// Encodes the response headers into JSON format.
pub fn encode_response_json<T: Serialize>(response: &T) -> Vec<u8> {
    let mut bytes_buffer: Vec<u8> = Vec::new();
    let _ = serde_json::to_writer(&mut bytes_buffer, response);
    bytes_buffer.push(b'\n'); // json.Encoder.Encode appends newline
    bytes_buffer
}

// Write parts count
pub fn set_parts_count_headers(w: &mut ::http::HeaderMap, obj_info: &ObjectInfo) {
    if obj_info.e_tag.contains("-") && obj_info.parts.len() > 0 {
        xhttp::hdr::set(w, xhttp::AMZ_MP_PARTS_COUNT, &obj_info.parts.len().to_string());
    }
}

/// What the object headers read besides the object: the process state (site region, lifecycle system, Veeam switch)
/// and the request context (the client the reply goes to).
#[derive(Clone, Copy)]
pub struct HeaderEnv<'a> {
    pub app: &'a AppState,
    pub ctx: &'a Ctx,
}

// Write object header
pub async fn set_object_headers(env: &HeaderEnv<'_>, w: &mut ::http::HeaderMap, obj_info: ObjectInfo, rs: Option<HTTPRangeSpec>, options: ObjectOptions) -> Result<()> {
    let mut rs = rs;
    // set common headers
    set_common_headers(w, &env.app.cfg.site.read().region());

    // Set last modified time.
    let last_modified = obj_info.mod_time.to_http_date();
    xhttp::hdr::set(w, xhttp::LAST_MODIFIED, &last_modified);

    // Set Etag if available.
    if obj_info.e_tag != "" {
        xhttp::hdr::set(w, xhttp::E_TAG, &format!("\"{}\"", obj_info.e_tag));
    }

    if obj_info.content_type != "" {
        xhttp::hdr::set(w, xhttp::CONTENT_TYPE, &obj_info.content_type);
    }

    if obj_info.content_encoding != "" {
        xhttp::hdr::set(w, xhttp::CONTENT_ENCODING, &obj_info.content_encoding);
    }

    if !obj_info.expires.is_zero() {
        xhttp::hdr::set(w, xhttp::EXPIRES, &obj_info.expires.to_http_date());
    }

    // Both the count and the optional values require permission to read tags.
    if options.tagging_count && obj_info.user_tags.len() > 0 {
        let tags = tags::parse_object_tags(&obj_info.user_tags).ok();
        if let Some(tags) = tags
            && tags.count() > 0 {
                xhttp::hdr::set(w, xhttp::AMZ_TAG_COUNT, &tags.count().to_string());
                if options.tagging {
                    // This is s3.lite only extension to return back tags along with the count.
                    xhttp::hdr::set(w, xhttp::AMZ_OBJECT_TAGGING, &obj_info.user_tags);
                }
            }
    }

    // Set all other user defined metadata.
    for (k, v) in obj_info.user_defined.iter() {
        let mut v = v.clone();
        // Empty values for object lock and retention can be skipped.
        if v == "" && equals(k, &[xhttp::AMZ_OBJECT_LOCK_MODE, xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE]) {
            continue;
        }

        if has_internal_prefix(k) {
            // Do not need to send any internal metadata
            // values to client.
            continue;
        }

        // Tag count and tag values are gated above by opts.TaggingCount / opts.Tagging.
        if equals(k, &[xhttp::AMZ_TAG_COUNT, xhttp::AMZ_OBJECT_TAGGING]) {
            continue;
        }

        // https://github.com/google/security-research/security/advisories/GHSA-76wf-9vgp-pj7w
        if equals(k, &[xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5]) {
            continue;
        }

        let mut is_set = false;
        for user_metadata_prefix in USER_METADATA_KEY_PREFIXES.iter() {
            if !strings_has_prefix_fold(k, user_metadata_prefix) {
                continue;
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
            // However, this splitting increases header size and can introduce errors, unlike Go's
            // mime package in s3.lite, which correctly encodes strings with fixed B/Q encodings,
            // avoiding S3's heuristic-driven issues.
            //
            // For s3.lite developers, decode S3 metadata with mime.WordDecoder, validate outputs,
            // report encoding bugs to AWS, and use ASCII-only metadata to ensure reliable S3 API
            // compatibility.
            // `v` holds Go string bytes: bytes that are not UTF-8 are escaped in the String (msgp::GoStringFromBytes), so the
            // encoder is given the String and works on the original bytes (EncodeGoStr), not on the escape characters.
            if needs_mime_encoding(&v) {
                // see https://github.com/golang/go/blob/release-branch.go1.24/src/net/mail/message.go#L325
                if v.contains(|c: char| "\"#$%&'(),.:;<>@[]^`{|}~".contains(c)) {
                    v = B_ENCODING.encode_go_str("UTF-8", &v);
                } else {
                    v = Q_ENCODING.encode_go_str("UTF-8", &v);
                }
            }
            xhttp::hdr::set(w, &k.to_lowercase(), &v);
            is_set = true;
            break;
        }

        if !is_set {
            xhttp::hdr::set(w, k, &v);
        }
    }

    let total_object_size = obj_info.get_actual_size()?;

    if rs.is_none() && options.part_number > 0 {
        rs = part_number_to_range_spec(&obj_info, options.part_number)?;
    }

    // For providing ranged content
    let (start, range_len) = rs.get_offset_length(total_object_size)?;

    // Set content length.
    xhttp::hdr::set(w, xhttp::CONTENT_LENGTH, &range_len.to_string());
    if rs.is_some() {
        let content_range = format!("bytes {}-{}/{}", start, start + range_len - 1, total_object_size);
        xhttp::hdr::set(w, xhttp::CONTENT_RANGE, &content_range);
    }

    // Set the relevant version ID as part of the response header.
    if obj_info.version_id != "" && obj_info.version_id != NULL_VERSION_ID {
        xhttp::hdr::set(w, xhttp::AMZ_VERSION_ID, &obj_info.version_id);
    }

    if obj_info.replication_status.string() != "" {
        xhttp::hdr::set(w, xhttp::AMZ_BUCKET_REPLICATION_STATUS, &obj_info.replication_status.string());
    }

    if obj_info.is_remote() {
        // Check if object is being restored. For more information on x-amz-restore header see
        // https://docs.aws.amazon.com/AmazonS3/latest/API/API_HeadObject.html#API_HeadObject_ResponseSyntax
        xhttp::hdr::set(w, xhttp::AMZ_STORAGE_CLASS, &filter_storage_class(&env.app.life, env.ctx, &obj_info.transitioned_object.tier));
    }

    if let Ok(lc) = env.app.ilm.lifecycle_sys.get_value(&obj_info.bucket).await {
        lc.set_prediction_headers(w, &obj_info.to_lifecycle_opts());
    }

    if let Some(v) = obj_info.user_defined.get(&format!("{}compression", RESERVED_METADATA_PREFIX)) {
        let mut v = v.clone();
        if let Some(i) = v.rfind('/') {
            v = v[i + 1..].to_string();
        }
        xhttp::hdr::set(w, xhttp::SRV_COMPRESSED, &v);
    }

    Ok(())
}

// needsEncoding reports whether s contains any bytes that need to be encoded.
// see mime.needsEncoding
pub(crate) fn needs_mime_encoding(text: &str) -> bool {
    for b in text.chars() {
        if (b < ' ' || b > '~') && b != '\t' {
            return true;
        }
    }
    false
}
