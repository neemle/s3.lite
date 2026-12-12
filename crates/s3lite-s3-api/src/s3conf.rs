//! The configuration of the s3s service: the limits and signature options of `S3Config`, virtual-host style addressing
//! under the configured domains (`S3Host`) and our bucket-name rules (`NameValidation`). The signing region is not checked by
//! s3s (`expected_region` stays unset): the old rules (`sigv4_verify::region_matches`, the lookups that sign with any region) are applied
//! by the access hook, which knows the operation.
use s3lite_kernel::domain::kernel::bucketname;
#[cfg(test)]
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_services::cmd::{is_reserved_host, GLOBAL_MAX_OBJECT_SIZE};
use s3s::config::{S3Config, S3ConfigProvider, StaticConfigProvider};
use s3s::host::{MultiDomain, S3Host, VirtualHost};
use s3s::validation::NameValidation;
use s3s::S3Result;
use std::sync::Arc;

/// The XML size limit shared by s3s and capture of checksum-protected object lock documents.
pub(crate) const XML_MAX_BODY_SIZE: usize = 20 * 1024 * 1024;

/// Everything the default of s3s sets stays, except: objects up to 5 TiB, and signature version 2 (header and presigned) is
/// accepted.
pub(crate) fn config() -> Arc<dyn S3ConfigProvider> {
    let mut config = S3Config::default();
    config.xml_max_body_size = XML_MAX_BODY_SIZE;
    config.put_object_max_size = Some(GLOBAL_MAX_OBJECT_SIZE as u64);
    config.post_object_max_file_size = GLOBAL_MAX_OBJECT_SIZE as u64;
    config.enable_sig_v2 = true;
    Arc::new(StaticConfigProvider::new(Arc::new(config)))
}

/// Bucket names follow the strict rules of the old request validity check.
pub(crate) struct StrictNames;

impl NameValidation for StrictNames {
    fn validate_bucket_name(&self, name: &str) -> bool {
        bucketname::validate_strict(name).is_ok()
    }
}

/// Virtual-host style addressing: `<bucket>.<domain>` under one of the configured domains is the bucket of the request; any
/// other host is a path-style host, as is `<reserved bucket>.<domain>` (the reserved name of the server). Built only when the
/// deployment has domains (`S3LITE_DOMAIN`).
pub(crate) struct Domains {
    inner: MultiDomain,
    domains: Vec<String>,
    reserved: Option<String>,
}

impl Domains {
    /// None when no domain is configured (or the list is not usable: the requests are then path-style only). The reserved name is
    /// the native one.
    #[cfg(test)]
    pub(crate) fn of(domains: &[String]) -> Option<Domains> {
        Self::for_volume(domains, Some(SYS_RESERVED_BUCKET))
    }

    /// [`Domains::of`] on a volume that reserves the bucket name `reserved` (none: no name): `<reserved>.<domain>` is the server and
    /// every other `<bucket>.<domain>`, `s3lite` included on the volume of another server, is a bucket.
    pub(crate) fn for_volume(domains: &[String], reserved: Option<&str>) -> Option<Domains> {
        let path_style = crate::sure::sure(regex::RegexSet::new([".*"]));
        let inner = MultiDomain::new(domains).ok()?.with_path_style_hosts(path_style);
        Some(Domains { inner, domains: domains.to_vec(), reserved: reserved.map(str::to_string) })
    }
}

impl S3Host for Domains {
    fn parse_host_header<'a>(&'a self, host: &'a str) -> S3Result<VirtualHost<'a>> {
        // The same comparison as the resource of the request (a port does not matter).
        let name = xnet::parse_host(host).map(|parsed| parsed.name).unwrap_or_default();
        if self.domains.iter().any(|domain| is_reserved_host(&name, domain, self.reserved.as_deref())) {
            return Ok(VirtualHost::new(host));
        }
        self.inner.parse_host_header(host)
    }
}

#[cfg(test)]
mod tests;
