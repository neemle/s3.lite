use crate::cmd::*;
use crate::prelude::*;
use s3lite_kernel::domain::kernel::vendor::active;
use crate::internal::http as xhttp;
use crate::s3_client as s3c;
use crate::pkg::net as xnet;
use crate::internal::{crypto, hash, rest};
use crate::cmd::utils::object_err_view::ObjectErrView;
use crate::cmd::utils::constants::{GLOBAL_MAX_OBJECT_SIZE, GLOBAL_MIN_PART_SIZE};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "bytes", "context", "crypto/md5", "crypto/tls", "encoding/base64", "encoding/json", "encoding/xml",
// "errors", "fmt", "io", "maps", "net/http", "net/url", "os", "path", "path/filepath", "runtime",
// "runtime/pprof", "runtime/trace", "slices", "strings", "sync", "time"
// "github.com/coreos/go-oidc/v3/oidc"
// "github.com/dustin/go-humanize"
// "github.com/felixge/fgprof"
// "madmin-go/v3"
// xaudit "madmin-go/v3/logger/audit"
// "s3client"
// "internal/config"
// "internal/config/api"
// xtls "internal/config/identity/tls"
// "internal/config/storageclass"
// "internal/crypto"
// "internal/handlers"
// "internal/hash"
// xhttp "internal/http"
// ioutilx "internal/ioutil"
// "internal/logger"
// "internal/logger/message/audit"
// "internal/rest"
// "mux"
// "pkg/certs"
// "pkg/env"
// xnet "pkg/net"
// "golang.org/x/oauth2"




































// IsErrIgnored returns whether given error is ignored or not.
pub fn is_err_ignored(err: &Error, ignored_errs: &[&dyn s3lite_errkit::ErrMatch]) -> bool {
    is_err(err, ignored_errs)
}

// IsErr returns whether given error is exact error.
pub fn is_err(err: &Error, errs: &[&dyn s3lite_errkit::ErrMatch]) -> bool {
    for exact_err in errs.iter() {
        if exact_err.matches(err) {
            return true;
        }
    }
    false
}

// ErrorRespToObjectError converts s3.lite errors to s3.lite object layer errors. An error that is not an s3.lite
// error response is returned as it is.
pub fn error_resp_to_object_error(err: Error, parameters: &[&str]) -> Error {
    resp_to_object_error(&err, parameters).unwrap_or(err)
}

// objectErrView is ErrorRespToObjectError for callers that only look at the result and keep their `err`.
pub fn object_err_view<'a>(err: &'a Error, parameters: &[&str]) -> ObjectErrView<'a> {
    resp_to_object_error(err, parameters).map_or(ObjectErrView::Kept(err), ObjectErrView::Converted)
}

// respToObjectError is the object layer error that `err` converts to, or None when `err` is kept as it is.
pub fn resp_to_object_error(err: &Error, parameters: &[&str]) -> Option<Error> {
    let [bucket, object, version_id] = [0, 1, 2].map(|i| parameters.get(i).copied().unwrap_or(""));
    if xnet::is_network_or_host_down(err, false) {
        return Some(Error::new(BackendDown { err: err.to_string() }));
    }
    // We don't interpret non s3.lite errors. As s3.lite errors will
    // have StatusCode to help to convert to object errors.
    let srv_err = s3lite_errkit::find::<_, s3c::ErrorResponse>(err)?;
    if srv_err.status_code == 405 {
        // http.StatusMethodNotAllowed
        return Some(to_object_err(anyhow::Error::new(RequestError::MethodNotAllowed), &[bucket, object]));
    }
    quorum_resp_err(&srv_err.code, bucket, object)
        .or_else(|| bucket_resp_err(&srv_err.code, bucket))
        .or_else(|| object_resp_err(&srv_err.code, bucket, object, version_id))
}

fn quorum_resp_err(code: &str, bucket: &str, object: &str) -> Option<Error> {
    Some(match code {
        "SlowDownWrite" => Error::new(InsufficientWriteQuorum { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }),
        "SlowDownRead" => Error::new(InsufficientReadQuorum { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }),
        "PreconditionFailed" => Error::new(PreConditionFailed {}),
        "InvalidRange" => Error::new(InvalidRange::default()),
        _ => return None,
    })
}

fn bucket_resp_err(code: &str, bucket: &str) -> Option<Error> {
    Some(match code {
        "BucketAlreadyOwnedByYou" => Error::new(BucketAlreadyOwnedByYou::default()),
        "BucketNotEmpty" => Error::new(BucketNotEmpty::default()),
        "NoSuchBucketPolicy" => Error::new(BucketPolicyNotFound::default()),
        "NoSuchLifecycleConfiguration" => Error::new(BucketLifecycleNotFound::default()),
        "InvalidBucketName" => Error::new(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }),
        "NoSuchBucket" => Error::new(BucketNotFound { bucket: bucket.to_string(), ..Default::default() }),
        _ => return None,
    })
}

fn object_resp_err(code: &str, bucket: &str, object: &str, version_id: &str) -> Option<Error> {
    Some(match code {
        "InvalidPart" => Error::new(InvalidPart::default()),
        "NoSuchKey" | "NoSuchVersion" => not_found_resp_err(code, bucket, object, version_id),
        code if active().strip_error_prefix(code) == Some("InvalidObjectName") => Error::new(ObjectNameInvalid::default()),
        "AccessDenied" => Error::new(PrefixAccessDenied { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }),
        "XAmzContentSHA256Mismatch" => Error::new(hash::SHA256Mismatch::default()),
        "NoSuchUpload" => Error::new(InvalidUploadID::default()),
        "EntityTooSmall" => Error::new(PartTooSmall::default()),
        "ReplicationPermissionCheck" => Error::new(ReplicationPermissionCheck {}),
        _ => return None,
    })
}

// NoSuchKey / NoSuchVersion: the object when the request named one, else the bucket.
fn not_found_resp_err(code: &str, bucket: &str, object: &str, version_id: &str) -> Error {
    if object == "" {
        return Error::new(BucketNotFound { bucket: bucket.to_string(), ..Default::default() });
    }
    let version_id = if code == "NoSuchVersion" { version_id } else { "" };
    Error::new(ObjectNotFound { bucket: bucket.to_string(), object: object.to_string(), version_id: version_id.to_string(), ..Default::default() })
}

// returns 'true' if either string has space in the
// - beginning of a string
// OR
// - end of a string
pub fn has_space_be(text: &str) -> bool {
    text.trim() != text
}

// cloneMSS will clone a map[string]string.
// If input is nil an empty map is returned, not nil.
pub fn clone_mss(source: &HashMap<String, String>) -> HashMap<String, String> {
    let mut copy: HashMap<String, String> = HashMap::with_capacity(source.len());
    copy.extend(source.iter().map(|(k, value)| (k.clone(), value.clone())));
    copy
}

// goUUIDParseErr - the text google/uuid's Parse gives for a string that failed to parse.
pub fn wire_uuid_parse_err(text: &str) -> String {
    match text.len() {
        36 | 38 | 32 => "invalid UUID format".to_string(),
        45 => match text.get(..9) {
            Some(prefix) if prefix.eq_ignore_ascii_case("urn:uuid:") => "invalid UUID format".to_string(),
            prefix => format!("invalid urn prefix: {:?}", prefix.unwrap_or(text)),
        },
        n => format!("invalid UUID length: {n}"),
    }
}

// validateLengthAndChecksum returns if a content checksum is set: a Content-MD5 that decodes, or a checksum header that
// parses (the body is checked against it by the one that reads it).
pub fn validate_length_and_checksum(request_head: &ReqHead) -> bool {
    let md_five = xhttp::hdr::get(&request_head.headers, xhttp::CONTENT_MD5);
    if !md_five.is_empty() {
        use base64::Engine;
        return base64::engine::general_purpose::STANDARD.decode(&md_five).is_ok();
    }
    matches!(hash::get_content_checksum(&request_head.headers), Ok(Some(_)))
}

// isMaxObjectSize - verify if max object size
pub fn is_max_object_size(size: i64) -> bool {
    size > GLOBAL_MAX_OBJECT_SIZE
}

// Check if part size is more than or equal to minimum allowed size.
pub fn is_min_allowed_part_size(size: i64) -> bool {
    size >= GLOBAL_MIN_PART_SIZE
}

// isFile - returns whether given path is a file or not.
pub fn is_file(path: &str) -> bool {
    if let Ok(file_info) = std::fs::metadata(path) {
        return file_info.file_type().is_file();
    }

    false
}

// globalDNSCache.lookup_host as an xhttp.LookupHost
pub(super) fn global_dns_cache_lookup_host() -> Option<xhttp::LookupHost> {
    let cache = GLOBAL_DNS_CACHE.clone();
    Some(Arc::new(move |_ctx, host| {
        let cache = cache.clone();
        Box::pin(async move { cache.lookup_host(&host).await })
    }))
}

// connSettingsOf returns the connection settings every transport of the node starts from: the DNS cache, the
// trusted roots and the TCP options of the runtime state.
pub fn conn_settings_of(runtime: HostPorts<'_>) -> xhttp::ConnSettings {
    xhttp::ConnSettings {
        lookup_host: global_dns_cache_lookup_host(),
        root_c_as: global_root_cert_store(runtime).map(|store| (*store).clone()),
        tcp_options: runtime.options.tcp_options(),
        ..Default::default()
    }
}

// NewInternodeHTTPTransport returns a transport for internode s3.lite
// connections.
pub fn new_internode_http_transport(runtime: HostPorts<'_>, max_idle_conns_per_host: i32) -> Box<dyn Fn() -> Arc<dyn xhttp::RoundTripper> + Send + Sync> {
    xhttp::ConnSettings {
        dial_timeout: rest::DEFAULT_TIMEOUT,
        cipher_suites: crypto::tls_ciphers(),
        enable_http2: false,
        ..conn_settings_of(runtime)
    }
    .new_internode_http_transport(max_idle_conns_per_host)
}

#[cfg(test)]
#[path = "err_resp_tests.rs"]
mod err_resp_tests;
