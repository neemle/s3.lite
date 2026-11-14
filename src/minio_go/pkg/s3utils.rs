//! github.com/minio/minio-go/v7/pkg/s3utils
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use regex::Regex;

// Sentinel value for 'null' s3 error codes etc.
static ipAddress: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\d+\.){3}\d+$").unwrap());
static validBucketName: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9\.\-_:]{1,61}[A-Za-z0-9]$").unwrap());
static validBucketNameStrict: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-z0-9][a-z0-9\.\-]{1,61}[a-z0-9]$").unwrap());
static reservedObjectNames: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[a-zA-Z0-9\-_.~/]+$").unwrap());
static amazonS3Host: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3[.-]?(.*?)\.amazonaws\.com$").unwrap());
static amazonS3ChinaHost: Lazy<Regex> = Lazy::new(|| Regex::new(r"^s3\.(cn.*?)\.amazonaws\.com\.cn$").unwrap());
static elbAmazonRegex: Lazy<Regex> = Lazy::new(|| Regex::new(r"elb(.*?)\.amazonaws\.com$").unwrap());
static elbAmazonCnRegex: Lazy<Regex> = Lazy::new(|| Regex::new(r"elb(.*?)\.amazonaws\.com\.cn$").unwrap());

// Regions that are unreachable: the rest are inferred from the endpoint name.
fn regionFromEndpointHost(host: &str) -> String {
    if let Some(c) = amazonS3ChinaHost.captures(host) {
        return c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
    }
    if let Some(c) = amazonS3Host.captures(host) {
        let r = c.get(1).map(|m| m.as_str()).unwrap_or("");
        return match r {
            "" | "external-1" | "dualstack" => "us-east-1".to_string(),
            other => other.trim_start_matches("dualstack.").trim_start_matches("dualstack").trim_matches('.').to_string(),
        };
    }
    String::new()
}

// GetRegionFromURL - returns a region from url host.
pub fn GetRegionFromURL(host: &str) -> String {
    let host = host.split(':').next().unwrap_or("");
    if host == "" {
        return String::new();
    }
    if elbAmazonRegex.is_match(host) || elbAmazonCnRegex.is_match(host) {
        return String::new();
    }
    regionFromEndpointHost(host)
}

// IsAmazonEndpoint - Match if it is exactly Amazon S3 endpoint.
pub fn IsAmazonEndpoint(host: &str) -> bool {
    let h = host.split(':').next().unwrap_or("");
    if h == "s3.amazonaws.com" || h == "s3-external-1.amazonaws.com" || h == "s3.cn-north-1.amazonaws.com.cn" {
        return true;
    }
    amazonS3Host.is_match(h) || amazonS3ChinaHost.is_match(h)
}

// IsAmazonFIPSGovCloudEndpoint - match if the endpoint is FIPS and GovCloud.
pub fn IsAmazonFIPSGovCloudEndpoint(host: &str) -> bool {
    let h = host.split(':').next().unwrap_or("");
    h == "s3-fips-us-gov-west-1.amazonaws.com" || h == "s3-fips.us-gov-west-1.amazonaws.com" || h == "s3-fips.us-gov-east-1.amazonaws.com"
}

// IsGoogleEndpoint - Match if it is exactly Google cloud storage endpoint.
pub fn IsGoogleEndpoint(host: &str) -> bool {
    host.split(':').next().unwrap_or("") == "storage.googleapis.com"
}

// IsAliyunOSSEndpoint - Match if it is exactly Aliyun OSS endpoint.
pub fn IsAliyunOSSEndpoint(host: &str) -> bool {
    host.split(':').next().unwrap_or("").ends_with("aliyuncs.com")
}

// IsVirtualHostSupported - verifies if bucketName can be part of
// virtual host. Currently only Amazon S3 and Google Cloud Storage
// would support this.
pub fn IsVirtualHostSupported(isSecure: bool, host: &str, bucketName: &str) -> bool {
    // bucketName can be present in virtual host style URL only if
    // the bucketName is DNS compatible and, for https, contains no dots.
    if isSecure && bucketName.contains('.') {
        return false;
    }
    IsAmazonEndpoint(host) || IsGoogleEndpoint(host)
}

// EncodePath encode the strings from UTF-8 byte representations to HTML hex escape sequences
//
// This is necessary since regular url.Parse() and url.Encode() functions do not support UTF-8
// non english characters cannot be parsed due to the nature in which url.Encode() is written
//
// This function on the other hand is a direct replacement for url.Encode() technique to support
// pretty much every UTF-8 character.
pub fn EncodePath(pathName: &str) -> String {
    if reservedObjectNames.is_match(pathName) {
        return pathName.to_string();
    }
    let mut encodedPathname = String::with_capacity(pathName.len() * 2);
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
                continue;
            }
            _ => {
                let mut buf = [0u8; 4];
                for b in s.encode_utf8(&mut buf).as_bytes() {
                    encodedPathname.push_str(&format!("%{:02X}", b));
                }
            }
        }
    }
    encodedPathname
}

// QueryEncode - encodes query values in their URL encoded form. In
// addition to the percent encoding performed by urlEncodePath() used
// here, it also percent encodes '/' (forward slash)
pub fn QueryEncode(v: &HashMap<String, Vec<String>>) -> String {
    if v.is_empty() {
        return String::new();
    }
    let mut keys: Vec<&String> = v.keys().collect();
    keys.sort();
    let mut buf = String::new();
    for k in keys {
        let vs = &v[k];
        let prefix = format!("{}=", QueryEscape(k));
        for v in vs {
            if buf.len() > 0 {
                buf.push('&');
            }
            buf.push_str(&prefix);
            buf.push_str(&QueryEscape(v));
        }
    }
    buf
}

// QueryEscape escapes the string so it can be safely placed
// inside a URL query.
pub fn QueryEscape(s: &str) -> String {
    EncodePath(s).replace('/', "%2F")
}

// if object matches reserved string, no need to encode them
// (Go: s3utils.IsValidBucketName)
pub fn IsValidBucketName(bucketName: &str) -> bool {
    CheckValidBucketName(bucketName).is_ok()
}

// IsValidBucketNameStrict - verifies if bucket name is valid (strict, no uppercase).
pub fn IsValidBucketNameStrict(bucketName: &str) -> bool {
    CheckValidBucketNameStrict(bucketName).is_ok()
}

// Common checker for both stricter and basic validation.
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

// CheckValidBucketName - checks if we have a valid input bucket name.
pub fn CheckValidBucketName(bucketName: &str) -> Result<()> {
    checkBucketNameCommon(bucketName, false)
}

// CheckValidBucketNameStrict - checks if we have a valid input bucket name.
// This is a stricter version.
// - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingBucket.html
pub fn CheckValidBucketNameStrict(bucketName: &str) -> Result<()> {
    checkBucketNameCommon(bucketName, true)
}

// CheckValidObjectNamePrefix - checks if we have a valid input object name prefix.
//   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub fn CheckValidObjectNamePrefix(objectName: &str) -> Result<()> {
    if objectName.len() > 1024 {
        return Err(anyhow!("Object name cannot be longer than 1024 characters"));
    }
    // (Rust strings are always valid UTF-8.)
    Ok(())
}

// CheckValidObjectName - checks if we have a valid input object name.
//   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub fn CheckValidObjectName(objectName: &str) -> Result<()> {
    if objectName.trim() == "" {
        return Err(anyhow!("Object name cannot be empty"));
    }
    CheckValidObjectNamePrefix(objectName)
}

// IsValidObjectName - verifies an object name in accordance with Amazon's requirements.
pub fn IsValidObjectName(objectName: &str) -> bool {
    CheckValidObjectName(objectName).is_ok()
}

// IsValidObjectPrefix - verifies if object key prefix is valid.
pub fn IsValidObjectPrefix(objectName: &str) -> bool {
    CheckValidObjectNamePrefix(objectName).is_ok()
}

// SumMD5Base64 calculate MD5 sum of data, base64 encoded.
pub fn SumMD5Base64(data: &[u8]) -> String {
    use base64::Engine as _;
    use md5::Digest;
    let mut h = md5::Md5::new();
    h.update(data);
    base64::engine::general_purpose::STANDARD.encode(h.finalize())
}

// SumSHA256Hex calculate SHA256 of data, hex encoded.
pub fn SumSHA256Hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(data))
}
