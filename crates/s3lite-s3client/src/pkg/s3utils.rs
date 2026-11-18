//! s3client/pkg/s3utils
#![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::LazyLock;
use regex::Regex;

static RESERVED_OBJECT_NAMES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9\-_.~/]+$").unwrap());
static AMAZON_S3_HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^s3[.-]?(.*?)\.amazonaws\.com$").unwrap());
static AMAZON_S3_CHINA_HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^s3\.(cn.*?)\.amazonaws\.com\.cn$").unwrap());
static ELB_AMAZON_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"elb(.*?)\.amazonaws\.com$").unwrap());
static ELB_AMAZON_CN_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"elb(.*?)\.amazonaws\.com\.cn$").unwrap());

// Regions that are unreachable: the rest are inferred from the endpoint name.
fn region_from_endpoint_host(host: &str) -> String {
    if let Some(captures) = AMAZON_S3_CHINA_HOST.captures(host) {
        return captures.get(1).map(|matched| matched.as_str().to_string()).unwrap_or_default();
    }
    if let Some(captures) = AMAZON_S3_HOST.captures(host) {
        let region = captures.get(1).map(|matched| matched.as_str()).unwrap_or("");
        return match region {
            "" | "external-1" | "dualstack" => "us-east-1".to_string(),
            other => other.trim_start_matches("dualstack.").trim_start_matches("dualstack").trim_matches('.').to_string(),
        };
    }
    String::new()
}

// GetRegionFromURL - returns a region from url host.
pub fn get_region_from_url(host: &str) -> String {
    let host = host.split(':').next().unwrap_or("");
    if host == "" {
        return String::new();
    }
    if ELB_AMAZON_REGEX.is_match(host) || ELB_AMAZON_CN_REGEX.is_match(host) {
        return String::new();
    }
    region_from_endpoint_host(host)
}

// IsAmazonEndpoint - Match if it is exactly Amazon S3 endpoint.
pub fn is_amazon_endpoint(host: &str) -> bool {
    let host_name = host.split(':').next().unwrap_or("");
    if host_name == "s3.amazonaws.com" || host_name == "s3-external-1.amazonaws.com" || host_name == "s3.cn-north-1.amazonaws.com.cn" {
        return true;
    }
    AMAZON_S3_HOST.is_match(host_name) || AMAZON_S3_CHINA_HOST.is_match(host_name)
}

// IsAmazonFIPSGovCloudEndpoint - match if the endpoint is FIPS and GovCloud.
pub fn is_amazon_fips_gov_cloud_endpoint(host: &str) -> bool {
    let host_name = host.split(':').next().unwrap_or("");
    host_name == "s3-fips-us-gov-west-1.amazonaws.com" || host_name == "s3-fips.us-gov-west-1.amazonaws.com" || host_name == "s3-fips.us-gov-east-1.amazonaws.com"
}

// IsGoogleEndpoint - Match if it is exactly Google cloud storage endpoint.
pub fn is_google_endpoint(host: &str) -> bool {
    host.split(':').next().unwrap_or("") == "storage.googleapis.com"
}

// IsAliyunOSSEndpoint - Match if it is exactly Aliyun OSS endpoint.
pub fn is_aliyun_oss_endpoint(host: &str) -> bool {
    host.split(':').next().unwrap_or("").ends_with("aliyuncs.com")
}

// IsVirtualHostSupported - verifies if bucketName can be part of
// virtual host. Currently only Amazon S3 and Google Cloud Storage
// would support this.
pub fn is_virtual_host_supported(is_secure: bool, host: &str, bucket_name: &str) -> bool {
    // bucketName can be present in virtual host style URL only if
    // the bucketName is DNS compatible and, for https, contains no dots.
    if is_secure && bucket_name.contains('.') {
        return false;
    }
    is_amazon_endpoint(host) || is_google_endpoint(host)
}

// EncodePath encode the strings from UTF-8 byte representations to HTML hex escape sequences
//
// This is necessary since regular url.Parse() and url.Encode() functions do not support UTF-8
// non english characters cannot be parsed due to the nature in which url.Encode() is written
//
// This function on the other hand is a direct replacement for url.Encode() technique to support
// pretty much every UTF-8 character.
pub fn encode_path(path_name: &str) -> String {
    if RESERVED_OBJECT_NAMES.is_match(path_name) {
        return path_name.to_string();
    }
    let mut encoded_pathname = String::with_capacity(path_name.len() * 2);
    for character in path_name.chars() {
        if character.is_ascii_alphanumeric() {
            // §2.3 Unreserved characters (mark)
            encoded_pathname.push(character);
            continue;
        }
        match character {
            '-' | '_' | '.' | '~' | '/' => {
                // §2.3 Unreserved characters (mark)
                encoded_pathname.push(character);
                continue;
            }
            _ => {
                let mut buffer = [0u8; 4];
                for byte in character.encode_utf8(&mut buffer).as_bytes() {
                    encoded_pathname.push_str(&format!("%{byte:02X}"));
                }
            }
        }
    }
    encoded_pathname
}

// QueryEncode - encodes query values in their URL encoded form. In
// addition to the percent encoding performed by urlEncodePath() used
// here, it also percent encodes '/' (forward slash)
pub fn query_encode(values: &HashMap<String, Vec<String>>) -> String {
    s3lite_urlkit::Values::from(values).encode_value().replace('+', "%20")
}

// QueryEscape escapes the string so it can be safely placed
// inside a URL query (the S3 escaping with %20 for a space).
pub fn query_escape(text: &str) -> String {
    s3lite_urlkit::s3_escape(text).replace('+', "%20")
}

// Bucket-name validation lives in s3lite-kernel (domain::kernel::bucketname) so that callers below the S3 client
// (object layer, HTTP middleware) need not depend on this crate; the Go spellings stay reachable from here.
pub use s3lite_kernel::domain::kernel::bucketname::{
    check_valid_bucket_name, check_valid_bucket_name_strict, is_valid_bucket_name, is_valid_bucket_name_strict,
};

// CheckValidObjectNamePrefix - checks if we have a valid input object name prefix.
//   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub fn check_valid_object_name_prefix(object_name: &str) -> Result<()> {
    if object_name.len() > 1024 {
        return Err(anyhow!("Object name cannot be longer than 1024 characters"));
    }
    // (Rust strings are always valid UTF-8.)
    Ok(())
}

// CheckValidObjectName - checks if we have a valid input object name.
//   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub fn check_valid_object_name(object_name: &str) -> Result<()> {
    if object_name.trim() == "" {
        return Err(anyhow!("Object name cannot be empty"));
    }
    check_valid_object_name_prefix(object_name)
}

// IsValidObjectName - verifies an object name in accordance with Amazon's requirements.
pub fn is_valid_object_name(object_name: &str) -> bool {
    check_valid_object_name(object_name).is_ok()
}

// IsValidObjectPrefix - verifies if object key prefix is valid.
pub fn is_valid_object_prefix(object_name: &str) -> bool {
    check_valid_object_name_prefix(object_name).is_ok()
}

// SumMD5Base64 calculate MD5 sum of data, base64 encoded.
pub fn sum_md5_base64(data: &[u8]) -> String {
    use base64::Engine as _;
    use md5::Digest;
    let mut hasher = md5::Md5::new();
    hasher.update(data);
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

// SumSHA256Hex calculate SHA256 of data, hex encoded.
pub fn sum_sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(data))
}
