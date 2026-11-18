//! s3client/pkg/s3utils
#![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::LazyLock;
use regex::Regex;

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
pub(crate) fn get_region_from_url(host: &str) -> String {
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
pub(crate) fn is_amazon_endpoint(host: &str) -> bool {
    let host_name = host.split(':').next().unwrap_or("");
    if host_name == "s3.amazonaws.com" || host_name == "s3-external-1.amazonaws.com" || host_name == "s3.cn-north-1.amazonaws.com.cn" {
        return true;
    }
    AMAZON_S3_HOST.is_match(host_name) || AMAZON_S3_CHINA_HOST.is_match(host_name)
}

// IsGoogleEndpoint - Match if it is exactly Google cloud storage endpoint.
pub(crate) fn is_google_endpoint(host: &str) -> bool {
    host.split(':').next().unwrap_or("") == "storage.googleapis.com"
}

// IsVirtualHostSupported - verifies if bucketName can be part of
// virtual host. Currently only Amazon S3 and Google Cloud Storage
// would support this.
pub(crate) fn is_virtual_host_supported(is_secure: bool, host: &str, bucket_name: &str) -> bool {
    // bucketName can be present in virtual host style URL only if
    // the bucketName is DNS compatible and, for https, contains no dots.
    if is_secure && bucket_name.contains('.') {
        return false;
    }
    is_amazon_endpoint(host) || is_google_endpoint(host)
}

// Bucket-name validation lives in s3lite-kernel (domain::kernel::bucketname) so that callers below the S3 client
// (object layer, HTTP middleware) need not depend on this crate; the Go spellings stay reachable from here.
pub use s3lite_kernel::domain::kernel::bucketname::{
    check_valid_bucket_name, check_valid_bucket_name_strict, is_valid_bucket_name, is_valid_bucket_name_strict,
};

// CheckValidObjectNamePrefix - checks if we have a valid input object name prefix.
//   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub(crate) fn check_valid_object_name_prefix(object_name: &str) -> Result<()> {
    if object_name.len() > 1024 {
        return Err(anyhow!("Object name cannot be longer than 1024 characters"));
    }
    // (Rust strings are always valid UTF-8.)
    Ok(())
}

// CheckValidObjectName - checks if we have a valid input object name.
//   - http://docs.aws.amazon.com/AmazonS3/latest/dev/UsingMetadata.html
pub(crate) fn check_valid_object_name(object_name: &str) -> Result<()> {
    if object_name.trim() == "" {
        return Err(anyhow!("Object name cannot be empty"));
    }
    check_valid_object_name_prefix(object_name)
}

// SumMD5Base64 calculate MD5 sum of data, base64 encoded.
pub(crate) fn sum_md5_base64(data: &[u8]) -> String {
    use base64::Engine as _;
    use md5::Digest;
    let mut hasher = md5::Md5::new();
    hasher.update(data);
    base64::engine::general_purpose::STANDARD.encode(hasher.finalize())
}

// SumSHA256Hex calculate SHA256 of data, hex encoded.
pub(crate) fn sum_sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(data))
}
