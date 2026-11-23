//! s3client/pkg/s3utils
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use base64::Engine as _;

const AMAZON_SUFFIX: &str = ".amazonaws.com";
const AMAZON_CHINA_SUFFIX: &str = ".amazonaws.com.cn";

/// The part of an Amazon S3 endpoint name between `s3` and `.amazonaws.com` without the separator that follows `s3`
/// (`s3.eu-west-1.amazonaws.com` and `s3-eu-west-1.amazonaws.com` name `eu-west-1`).
fn amazon_s3_part(host: &str) -> Option<&str> {
    let middle = host.strip_prefix("s3")?.strip_suffix(AMAZON_SUFFIX)?;
    Some(middle.strip_prefix(['.', '-']).unwrap_or(middle))
}

/// The part of a China S3 endpoint name that starts with `cn` (`s3.cn-north-1.amazonaws.com.cn`).
fn amazon_china_s3_part(host: &str) -> Option<&str> {
    host.strip_prefix("s3.")?.strip_suffix(AMAZON_CHINA_SUFFIX).filter(|middle| middle.starts_with("cn"))
}

/// Elastic load balancer names carry no region of the endpoint.
fn is_elb_host(host: &str) -> bool {
    [AMAZON_SUFFIX, AMAZON_CHINA_SUFFIX].iter().any(|suffix| host.strip_suffix(suffix).is_some_and(|name| name.contains("elb")))
}

// Regions that are unreachable: the rest are inferred from the endpoint name.
fn region_from_endpoint_host(host: &str) -> String {
    if let Some(region) = amazon_china_s3_part(host) {
        return region.to_string();
    }
    match amazon_s3_part(host) {
        Some("" | "external-1" | "dualstack") => "us-east-1".to_string(),
        Some(other) => other.trim_start_matches("dualstack.").trim_start_matches("dualstack").trim_matches('.').to_string(),
        None => String::new(),
    }
}

// GetRegionFromURL - returns a region from url host.
pub(crate) fn get_region_from_url(host: &str) -> String {
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty() || is_elb_host(host) {
        return String::new();
    }
    region_from_endpoint_host(host)
}

// IsAmazonEndpoint - Match if it is exactly Amazon S3 endpoint.
pub(crate) fn is_amazon_endpoint(host: &str) -> bool {
    let host_name = host.split(':').next().unwrap_or("");
    amazon_s3_part(host_name).is_some() || amazon_china_s3_part(host_name).is_some()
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
