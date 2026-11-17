//! PORT OF go-src/cmd/api-headers.go (277 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use crate::internal::crypto;
use crate::internal::http as xhttp;
use crate::s3_client::pkg::tags;
use s3lite_xmlio as xxml;
use super::mime_words::{BEncoding, QEncoding};
use s3lite_ctx::Ctx;
use crate::vendor::net_http as http;
use s3lite_xmlio as xml;
use chrono::{DateTime, Utc};

// Returns a hexadecimal representation of time at the
// time response is sent to the client.
pub fn mustGetRequestID(t: Timestamp) -> String {
    format!("{:X}", t.timestamp_nanos_opt().unwrap_or(0))
}

// setEventStreamHeaders to allow proxies to avoid buffering proxy responses
pub fn setEventStreamHeaders(w: &mut dyn xhttp::ResponseWriter) {
    w.Header().Set(xhttp::ContentType, "text/event-stream");
    w.Header().Set(xhttp::CacheControl, "no-cache"); // nginx to turn off buffering
    w.Header().Set("X-Accel-Buffering", "no"); // nginx to turn off buffering
}

// Write http common headers
pub fn setCommonHeaders(w: &mut dyn xhttp::ResponseWriter) {
    // Set the "Server" http header.
    w.Header().Set(xhttp::ServerInfo, SrvStoreName);

    // Set `x-amz-bucket-region` only if region is set on the server
    // by default s3.lite uses an empty region.
    let region = app().cfg.site.read().Region();
    if region != "" {
        w.Header().Set(xhttp::AmzBucketRegion, &region);
    }
    w.Header().Set(xhttp::AcceptRanges, "bytes");

    // Remove sensitive information
    removeSensitive(w.Header());
}

// crypto::RemoveSensitiveHeaders on a shim header: the names it removes from the converted map are deleted from `h`.
fn removeSensitive(h: &mut http::Header) {
    let mut map = h.to_header_map();
    let before: Vec<::http::HeaderName> = map.keys().cloned().collect();
    crypto::RemoveSensitiveHeaders(&mut map);
    for name in before.iter().filter(|n| !map.contains_key(*n)) {
        h.Del(name.as_str());
    }
}

// Encodes the response headers into XML format.
pub fn encodeResponse<T: Serialize>(response: &T) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(xml::HEADER.as_bytes());
    // xml.NewEncoder(&buf).Encode(response); xml::Marshal writes Go's byte form (vendor/xml/part_03_go_style.rs)
    match xml::marshal(response) {
        Ok(b) => buf.extend_from_slice(addS3XMLNS(&String::from_utf8_lossy(&b)).as_bytes()),
        Err(err) => {
            bugLogIf(&GlobalContext, err, &[]);
            return Vec::new();
        }
    }
    buf
}

// Go declares `XMLName xml.Name `xml:"http://s3.amazonaws.com/doc/2006-03-01/ <Root>"`` on these response
// structs, which makes encoding/xml emit xmlns="..." on the root element. serde/quick-xml cannot express
// that on the struct, so inject it here for the same set of root elements.
pub(crate) fn addS3XMLNS(s: &str) -> std::borrow::Cow<'_, str> {
    const ROOTS: &[&str] = &[
        "CompleteMultipartUploadResult", "CopyObjectResult", "CopyPartResult", "DeleteResult",
        "InitiateMultipartUploadResult", "ListAllMyBucketsResult", "ListBucketResult",
        "ListMultipartUploadsResult", "ListPartsResult", "ListVersionsResult", "LocationConstraint",
        "PolicyStatus", "RestoreRequest",
    ];
    if let Some(rest) = s.strip_prefix('<') {
        let end = rest.find(|c: char| c == '>' || c == ' ' || c == '/').unwrap_or(rest.len());
        let name = &rest[..end];
        if ROOTS.contains(&name) && !rest[end..].starts_with(" xmlns") {
            return std::borrow::Cow::Owned(format!("<{} xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"{}", name, &rest[end..]));
        }
        // sts-datatypes.go: `xml:"https://sts.amazonaws.com/doc/2011-06-15/ AssumeRole...Response"`; clients such as
        // S3 client refuse an STS response without the namespace.
        const STS_ROOTS: &[&str] = &[
            "AssumeRoleResponse", "AssumeRoleWithWebIdentityResponse", "AssumeRoleWithClientGrantsResponse",
            "AssumeRoleWithLDAPIdentityResponse", "AssumeRoleWithCertificateResponse", "AssumeRoleWithCustomTokenResponse", "ErrorResponse",
        ];
        if STS_ROOTS.contains(&name) && !rest[end..].starts_with(" xmlns") {
            return std::borrow::Cow::Owned(format!("<{} xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"{}", name, &rest[end..]));
        }
    }
    std::borrow::Cow::Borrowed(s)
}

// Use this encodeResponseList() to support control characters
// this function must be used by only ListObjects() for objects
// with control characters, this is a specialized extension
// to support AWS S3 compatible behavior.
//
// Do not use this function for anything other than ListObjects()
// variants, please open a github discussion if you wish to use
// this in other places.
pub fn encodeResponseList<T: Serialize>(response: &T) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(xxml::HEADER.as_bytes());
    // TODO(port): xxml.NewEncoder (xml encoder tolerating control chars)
    match xxml::marshal_lenient(response) {
        Ok(b) => buf.extend_from_slice(addS3XMLNS(&String::from_utf8_lossy(&b)).as_bytes()),
        Err(err) => {
            bugLogIf(&GlobalContext, err, &[]);
            return Vec::new();
        }
    }
    buf
}

// Encodes the response headers into JSON format.
pub fn encodeResponseJSON<T: Serialize>(response: &T) -> Vec<u8> {
    let mut bytesBuffer: Vec<u8> = Vec::new();
    let _ = serde_json::to_writer(&mut bytesBuffer, response);
    bytesBuffer.push(b'\n'); // json.Encoder.Encode appends newline
    bytesBuffer
}

// Write parts count
pub fn setPartsCountHeaders(w: &mut dyn xhttp::ResponseWriter, objInfo: &ObjectInfo) {
    if objInfo.ETag.contains("-") && objInfo.Parts.len() > 0 {
        w.Header().insert(xhttp::AmzMpPartsCount.to_string(), vec![objInfo.Parts.len().to_string()]);
    }
}

// Write object header
pub async fn setObjectHeaders(ctx: &Ctx, w: &mut dyn xhttp::ResponseWriter, objInfo: ObjectInfo, rs: Option<HTTPRangeSpec>, opts: ObjectOptions) -> Result<()> {
    let mut rs = rs;
    // set common headers
    setCommonHeaders(w);

    // Set last modified time.
    let lastModified = objInfo.ModTime.to_http_date();
    w.Header().Set(xhttp::LastModified, &lastModified);

    // Set Etag if available.
    if objInfo.ETag != "" {
        w.Header().insert(xhttp::ETag.to_string(), vec![format!("\"{}\"", objInfo.ETag)]);
    }

    if objInfo.ContentType != "" {
        w.Header().Set(xhttp::ContentType, &objInfo.ContentType);
    }

    if objInfo.ContentEncoding != "" {
        w.Header().Set(xhttp::ContentEncoding, &objInfo.ContentEncoding);
    }

    if !objInfo.Expires.is_zero() {
        w.Header().Set(xhttp::Expires, &objInfo.Expires.to_http_date());
    }

    // Both the count and the optional values require permission to read tags.
    if opts.TaggingCount && objInfo.UserTags.len() > 0 {
        let tags = tags::ParseObjectTags(&objInfo.UserTags).ok();
        if let Some(tags) = tags
            && tags.Count() > 0 {
                w.Header().insert(xhttp::AmzTagCount.to_string(), vec![tags.Count().to_string()]);
                if opts.Tagging {
                    // This is s3.lite only extension to return back tags along with the count.
                    w.Header().insert(xhttp::AmzObjectTagging.to_string(), vec![objInfo.UserTags.clone()]);
                }
            }
    }

    // Set all other user defined metadata.
    for (k, v) in objInfo.UserDefined.iter() {
        let mut v = v.clone();
        // Empty values for object lock and retention can be skipped.
        if v == "" && equals(k, &[xhttp::AmzObjectLockMode, xhttp::AmzObjectLockRetainUntilDate]) {
            continue;
        }

        if has_internal_prefix(k) {
            // Do not need to send any internal metadata
            // values to client.
            continue;
        }

        // Tag count and tag values are gated above by opts.TaggingCount / opts.Tagging.
        if equals(k, &[xhttp::AmzTagCount, xhttp::AmzObjectTagging]) {
            continue;
        }

        // https://github.com/google/security-research/security/advisories/GHSA-76wf-9vgp-pj7w
        if equals(k, &[xhttp::AmzMetaUnencryptedContentLength, xhttp::AmzMetaUnencryptedContentMD5]) {
            continue;
        }

        let mut isSet = false;
        for userMetadataPrefix in userMetadataKeyPrefixes.iter() {
            if !stringsHasPrefixFold(k, userMetadataPrefix) {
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
            if needsMimeEncoding(&v) {
                // see https://github.com/golang/go/blob/release-branch.go1.24/src/net/mail/message.go#L325
                if v.contains(|c: char| "\"#$%&'(),.:;<>@[]^`{|}~".contains(c)) {
                    v = BEncoding.EncodeGoStr("UTF-8", &v);
                } else {
                    v = QEncoding.EncodeGoStr("UTF-8", &v);
                }
            }
            w.Header().insert(k.to_lowercase(), vec![v.clone()]);
            isSet = true;
            break;
        }

        if !isSet {
            w.Header().Set(k, &v);
        }
    }

    let mut start: i64 = 0;
    let mut rangeLen: i64 = 0;
    let totalObjectSize = objInfo.GetActualSize()?;

    if rs.is_none() && opts.PartNumber > 0 {
        rs = partNumberToRangeSpec(&objInfo, opts.PartNumber)?;
    }

    // For providing ranged content
    (start, rangeLen) = rs.GetOffsetLength(totalObjectSize)?;

    // Set content length.
    w.Header().Set(xhttp::ContentLength, &rangeLen.to_string());
    if rs.is_some() {
        let contentRange = format!("bytes {}-{}/{}", start, start + rangeLen - 1, totalObjectSize);
        w.Header().Set(xhttp::ContentRange, &contentRange);
    }

    // Set the relevant version ID as part of the response header.
    if objInfo.VersionID != "" && objInfo.VersionID != nullVersionID {
        w.Header().insert(xhttp::AmzVersionID.to_string(), vec![objInfo.VersionID.clone()]);
    }

    if objInfo.ReplicationStatus.String() != "" {
        w.Header().insert(xhttp::AmzBucketReplicationStatus.to_string(), vec![objInfo.ReplicationStatus.String()]);
    }

    if objInfo.IsRemote() {
        // Check if object is being restored. For more information on x-amz-restore header see
        // https://docs.aws.amazon.com/AmazonS3/latest/API/API_HeadObject.html#API_HeadObject_ResponseSyntax
        w.Header().insert(xhttp::AmzStorageClass.to_string(), vec![filterStorageClass(ctx, &objInfo.TransitionedObject.Tier)]);
    }

    if let Ok(lc) = app().ilm.lifecycle_sys.Get(&objInfo.Bucket).await {
        http::set_headers(w, |h| lc.SetPredictionHeaders(h, &objInfo.ToLifecycleOpts()));
    }

    if let Some(v) = objInfo.UserDefined.get(&format!("{}compression", ReservedMetadataPrefix)) {
        let mut v = v.clone();
        if let Some(i) = v.rfind('/') {
            v = v[i + 1..].to_string();
        }
        w.Header().insert(xhttp::SrvCompressed.to_string(), vec![v]);
    }

    Ok(())
}

// needsEncoding reports whether s contains any bytes that need to be encoded.
// see mime.needsEncoding
pub fn needsMimeEncoding(s: &str) -> bool {
    for b in s.chars() {
        if (b < ' ' || b > '~') && b != '\t' {
            return true;
        }
    }
    false
}
