//! vendor shim `s3utils` (owner: G4) -- stand-in for github.com/minio/minio-go/v7/pkg/s3utils (real logic).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeMap;

// Sentinel URL is the default url value which is invalid.
// (Go compares against url.URL{}; here an empty host means "sentinel".)
fn isSentinelURL(endpointURL: &url::Url) -> bool {
    endpointURL.host_str().unwrap_or("").is_empty()
}

fn hostOf(endpointURL: &url::Url) -> String {
    // Go url.URL.Host includes the port when present.
    match (endpointURL.host_str(), endpointURL.port()) {
        (Some(h), Some(p)) => format!("{}:{}", h, p),
        (Some(h), None) => h.to_string(),
        _ => String::new(),
    }
}

// Regular expression used to parse the amazon s3 hosts.
static amazonS3HostHyphen: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3-(.*?)\.amazonaws\.com$").unwrap());
static amazonS3ChinaHost: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3\.(cn.*?)\.amazonaws\.com\.cn$").unwrap());
static amazonS3ChinaHostDualStack: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3\.dualstack\.(cn.*?)\.amazonaws\.com\.cn$").unwrap());
static amazonS3HostDot: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3\.(.*?)\.amazonaws\.com$").unwrap());
static amazonS3HostPrivateLink: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(?:bucket|accesspoint)\.vpce-.*?\.s3\.(.*?)\.vpce\.amazonaws\.com$").unwrap());
static amazonS3HostFIPS: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3-fips\.(.*?)\.amazonaws\.com$").unwrap());
static amazonS3HostFIPSDualStack: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3-fips\.dualstack\.(.*?)\.amazonaws\.com$").unwrap());
static amazonS3HostDualStack: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3\.dualstack\.(.*?)\.amazonaws\.com$").unwrap());
static amazonS3HostGovCloud: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3-us-gov-west-1\.amazonaws\.com$").unwrap());
static elbAmazonRegex: Lazy<Regex> = Lazy::new(|| Regex::new(r"elb(.*?)\.amazonaws\.com$").unwrap());
static elbAmazonCnRegex: Lazy<Regex> = Lazy::new(|| Regex::new(r"elb(.*?)\.amazonaws\.com\.cn$").unwrap());

fn firstCapture(re: &Regex, s: &str) -> Option<String> {
    re.captures(s).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

/// GetRegionFromURL - returns a region from url host.
pub fn GetRegionFromURL(endpointURL: &url::Url) -> String {
    if isSentinelURL(endpointURL) {
        return String::new();
    }
    let host = hostOf(endpointURL);
    if host == "s3-external-1.amazonaws.com" {
        return String::new();
    }

    // if elb's are used we cannot calculate which region it may be, just return empty.
    if elbAmazonRegex.is_match(&host) || elbAmazonCnRegex.is_match(&host) {
        return String::new();
    }
    if let Some(r) = firstCapture(&amazonS3HostDot, &host) {
        return r;
    }
    if IsAmazonFIPSEndpoint(endpointURL) {
        if let Some(r) = firstCapture(&amazonS3HostFIPS, &host) {
            return r;
        }
        return firstCapture(&amazonS3HostFIPSDualStack, &host).unwrap_or_default();
    }
    if IsAmazonPrivateLinkEndpoint(endpointURL) {
        return firstCapture(&amazonS3HostPrivateLink, &host).unwrap_or_default();
    }
    if let Some(r) = firstCapture(&amazonS3HostHyphen, &host) {
        return r;
    }
    if let Some(r) = firstCapture(&amazonS3ChinaHost, &host) {
        return r;
    }
    if let Some(r) = firstCapture(&amazonS3ChinaHostDualStack, &host) {
        return r;
    }
    String::new()
}

/// IsAmazonEndpoint - Match if it is exactly Amazon S3 endpoint.
pub fn IsAmazonEndpoint(endpointURL: &url::Url) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    let host = hostOf(endpointURL);
    if host == "s3-external-1.amazonaws.com" || host == "s3.amazonaws.com" || host == "s3.cn-north-1.amazonaws.com.cn" {
        return true;
    }
    GetRegionFromURL(endpointURL) != ""
}

/// IsAmazonGovCloudEndpoint - Match if it is exactly Amazon S3 GovCloud endpoint.
pub fn IsAmazonGovCloudEndpoint(endpointURL: &url::Url) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    let host = hostOf(endpointURL);
    host == "s3-us-gov-west-1.amazonaws.com"
        || host == "s3-us-gov-east-1.amazonaws.com"
        || IsAmazonFIPSGovCloudEndpoint(endpointURL)
}

/// IsAmazonFIPSGovCloudEndpoint - match if the endpoint is FIPS and GovCloud.
pub fn IsAmazonFIPSGovCloudEndpoint(endpointURL: &url::Url) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    IsAmazonFIPSEndpoint(endpointURL) && GetRegionFromURL(endpointURL).contains("us-gov-")
}

/// IsAmazonFIPSEndpoint - Match if it is exactly Amazon S3 FIPS endpoint.
pub fn IsAmazonFIPSEndpoint(endpointURL: &url::Url) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    let host = hostOf(endpointURL);
    amazonS3HostFIPS.is_match(&host) || amazonS3HostFIPSDualStack.is_match(&host)
}

/// IsAmazonPrivateLinkEndpoint - Match if it is exactly Amazon S3 PrivateLink interface endpoint
pub fn IsAmazonPrivateLinkEndpoint(endpointURL: &url::Url) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    amazonS3HostPrivateLink.is_match(&hostOf(endpointURL))
}

/// IsGoogleEndpoint - Match if it is exactly Google cloud storage endpoint.
pub fn IsGoogleEndpoint(endpointURL: &url::Url) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    hostOf(endpointURL) == "storage.googleapis.com"
}

/// Expects ascii encoded strings - from output of urlEncodePath
fn percentEncodeSlash(s: &str) -> String {
    s.replace('/', "%2F")
}

/// QueryEncode - encodes query values in their URL encoded form. In
/// addition to the percent encoding performed by urlEncodePath() used
/// here, it also percent encodes '/' (forward slash)
pub fn QueryEncode(v: &HashMap<String, Vec<String>>) -> String {
    let mut buf = String::new();
    let sorted: BTreeMap<&String, &Vec<String>> = v.iter().collect();
    for (k, vs) in sorted {
        let prefix = percentEncodeSlash(&EncodePath(k)) + "=";
        for v in vs {
            if !buf.is_empty() {
                buf.push('&');
            }
            buf.push_str(&prefix);
            buf.push_str(&percentEncodeSlash(&EncodePath(v)));
        }
    }
    buf
}

/// TagDecode - decodes canonical tag into map of key and value.
pub fn TagDecode(ctag: &str) -> HashMap<String, String> {
    if ctag.is_empty() {
        return HashMap::new();
    }
    let mut tags = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(ctag.as_bytes()) {
        tags.insert(k.into_owned(), v.into_owned());
    }
    tags
}

/// TagEncode - encodes tag values in their URL encoded form. In
/// addition to the percent encoding performed by urlEncodePath() used
/// here, it also percent encodes '/' (forward slash)
pub fn TagEncode(tags: &HashMap<String, String>) -> String {
    let sorted: BTreeMap<&String, &String> = tags.iter().collect();
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in sorted {
        s.append_pair(k, v);
    }
    s.finish()
}

/// if object matches reserved string, no need to encode them
static reservedObjectNames: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-zA-Z0-9\-_.~/]+$").unwrap());

/// EncodePath encode the strings from UTF-8 byte representations to HTML hex escape sequences
///
/// This is necessary since regular url.Parse() and url.Encode() functions do not support UTF-8
/// non english characters cannot be parsed due to the nature in which url.Encode() is written
///
/// This function on the other hand is a direct replacement for url.Encode() technique to support
/// pretty much every UTF-8 character.
pub fn EncodePath(pathName: &str) -> String {
    if reservedObjectNames.is_match(pathName) {
        return pathName.to_string();
    }
    let mut encodedPathname = String::new();
    for s in pathName.chars() {
        if s.is_ascii_alphanumeric() {
            // §2.3 Unreserved characters (mark)
            encodedPathname.push(s);
            continue;
        }
        match s {
            '-' | '_' | '.' | '~' | '/' => {
                // §2.3 Unreserved characters (mark)
                encodedPathname.push(s);
            }
            _ => {
                // Convert to 'percent-encoded' for every other byte of the rune.
                let mut buf = [0u8; 4];
                for r in s.encode_utf8(&mut buf).bytes() {
                    encodedPathname.push_str(&format!("%{:02X}", r));
                }
            }
        }
    }
    encodedPathname
}

/// We support '.' with bucket names but we fallback to using path
/// style requests instead for such buckets.
static validBucketName: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9\.\-_:]{1,61}[A-Za-z0-9]$").unwrap());

/// Invalid bucket name with double dot.
static validBucketNameStrict: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-z0-9][a-z0-9\.\-]{1,61}[a-z0-9]$").unwrap());

static ipAddress: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\d+\.){3}\d+$").unwrap());

/// IsValidIP parses input string for ip address validity.
pub fn IsValidIP(ip: &str) -> bool {
    ip.parse::<std::net::IpAddr>().is_ok()
}

/// IsVirtualHostSupported - verifies if bucketName can be part of
/// virtual host. Currently only Amazon S3 and Google Cloud Storage
/// would support this.
pub fn IsVirtualHostSupported(endpointURL: &url::Url, bucketName: &str) -> bool {
    if isSentinelURL(endpointURL) {
        return false;
    }
    // bucketName can be valid but '.' in the hostname will fail certificate
    // validation, so do not use host-style for such buckets.
    if endpointURL.scheme() == "https" && bucketName.contains('.') {
        return false;
    }
    // We only support amazon and google cloud storage endpoints for host-style.
    IsAmazonEndpoint(endpointURL) || IsGoogleEndpoint(endpointURL)
}

/// IsValidDomain validates if input string is a valid domain name.
pub fn IsValidDomain(host: &str) -> bool {
    // See RFC 1035, RFC 3696.
    let host = host.trim();
    if host.len() == 0 || host.len() > 255 {
        return false;
    }
    // host cannot start or end with "-"
    if host.ends_with('-') || host.starts_with('-') {
        return false;
    }
    // host cannot start or end with "_"
    if host.ends_with('_') || host.starts_with('_') {
        return false;
    }
    // host cannot start with a "."
    if host.starts_with('.') {
        return false;
    }
    // All non alphanumeric characters are invalid.
    if host.chars().any(|c| "`~!@#$%^&*()+={}[]|\\\"';:><?/".contains(c)) {
        return false;
    }
    // No need to regexp match, since the list is non-exhaustive.
    // We let it valid and fail later.
    true
}

/// IsValidEndpointURL - validates if input string is a valid Amazon S3 endpoint.
pub fn IsValidEndpointURL(endpointURL: &url::Url) -> Result<()> {
    if isSentinelURL(endpointURL) {
        return Err(anyhow!("Endpoint url cannot be empty."));
    }
    let p = endpointURL.path();
    if p != "/" && p != "" {
        return Err(anyhow!("Endpoint paths are not allowed."));
    }
    if !IsAmazonEndpoint(endpointURL) && !IsValidDomain(endpointURL.host_str().unwrap_or("")) {
        return Err(anyhow!("Endpoint url is invalid."));
    }
    Ok(())
}

/// Verify if input endpoint URL is valid.
pub fn IsValidBucketName(bucketName: &str) -> bool {
    checkBucketNameCommon(bucketName, false).is_ok()
}

fn checkBucketNameCommon(bucketName: &str, strict: bool) -> Result<()> {
    if bucketName.trim() == "" {
        return Err(anyhow!("Bucket name cannot be empty"));
    }
    if bucketName.len() < 3 {
        return Err(anyhow!("Bucket name cannot be shorter than 3 characters"));
    }
    if bucketName.len() > 63 {
        return Err(anyhow!("Bucket name cannot be longer than 63 characters"));
    }
    if ipAddress.is_match(bucketName) {
        return Err(anyhow!("Bucket name cannot be an ip address"));
    }
    if bucketName.contains("..") || bucketName.contains(".-") || bucketName.contains("-.") {
        return Err(anyhow!("Bucket name contains invalid characters"));
    }
    if strict {
        if !validBucketNameStrict.is_match(bucketName) {
            return Err(anyhow!("Bucket name contains invalid characters"));
        }
        return Ok(());
    }
    if !validBucketName.is_match(bucketName) {
        return Err(anyhow!("Bucket name contains invalid characters"));
    }
    Ok(())
}

/// CheckValidBucketName - checks if we have a valid input bucket name.
pub fn CheckValidBucketName(bucketName: &str) -> Result<()> {
    checkBucketNameCommon(bucketName, false)
}

/// CheckValidBucketNameStrict - checks if we have a valid input bucket name.
/// This is a stricter version.
/// - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingBucket.html
pub fn CheckValidBucketNameStrict(bucketName: &str) -> Result<()> {
    checkBucketNameCommon(bucketName, true)
}

/// CheckValidObjectNamePrefix - checks if we have a valid input object name prefix.
///   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub fn CheckValidObjectNamePrefix(objectName: &str) -> Result<()> {
    if objectName.len() > 1024 {
        return Err(anyhow!("Object name cannot be longer than 1024 characters"));
    }
    // &str is always valid UTF-8 in Rust (Go: utf8.ValidString check)
    Ok(())
}

/// CheckValidObjectName - checks if we have a valid input object name.
///   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub fn CheckValidObjectName(objectName: &str) -> Result<()> {
    if objectName.trim() == "" {
        return Err(anyhow!("Object name cannot be empty"));
    }
    CheckValidObjectNamePrefix(objectName)
}
