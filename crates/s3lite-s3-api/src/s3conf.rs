//! The configuration of the s3s service: the limits and signature options of `S3Config`, virtual-host style addressing
//! under the configured domains (`S3Host`) and our bucket-name rules (`NameValidation`). The signing region is not checked by
//! s3s (`expected_region` stays unset): the old rules (`sigv4_verify::region_matches`, the lookups that sign with any region) are applied
//! by the access hook, which knows the operation.
use s3lite_kernel::domain::kernel::bucketname;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use s3lite_services::cmd::GLOBAL_MAX_OBJECT_SIZE;
use s3s::config::{S3Config, S3ConfigProvider, StaticConfigProvider};
use s3s::host::{MultiDomain, S3Host, VirtualHost};
use s3s::validation::NameValidation;
use s3s::S3Result;
use std::sync::Arc;

/// Everything the default of s3s sets stays, except: objects up to 5 TiB, and signature version 2 (header and presigned) is
/// accepted.
pub(crate) fn config() -> Arc<dyn S3ConfigProvider> {
    let mut config = S3Config::default();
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
    reserved: Vec<String>,
}

impl Domains {
    /// None when no domain is configured (or the list is not usable: the requests are then path-style only).
    pub(crate) fn of(domains: &[String]) -> Option<Domains> {
        let path_style = regex::RegexSet::new([".*"]).ok()?;
        let inner = MultiDomain::new(domains).ok()?.with_path_style_hosts(path_style);
        let reserved = domains.iter().map(|domain| format!("{SYS_RESERVED_BUCKET}.{domain}")).collect();
        Some(Domains { inner, reserved })
    }
}

impl S3Host for Domains {
    fn parse_host_header<'a>(&'a self, host: &'a str) -> S3Result<VirtualHost<'a>> {
        if self.reserved.iter().any(|reserved| reserved == host) {
            return Ok(VirtualHost::new(host));
        }
        self.inner.parse_host_header(host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket_of(domains: &Domains, host: &str) -> Option<String> {
        domains.parse_host_header(host).unwrap().bucket().map(str::to_string)
    }

    #[test]
    fn a_host_under_a_domain_names_the_bucket() {
        let domains = Domains::of(&["s3.example.com".to_string()]).unwrap();
        assert_eq!(bucket_of(&domains, "photos.s3.example.com"), Some("photos".to_string()));
        assert_eq!(bucket_of(&domains, "photos.s3.example.com:9000"), Some("photos".to_string()));
        assert_eq!(bucket_of(&domains, "s3.example.com"), None);
    }

    #[test]
    fn any_other_host_is_a_path_style_host() {
        let domains = Domains::of(&["s3.example.com".to_string()]).unwrap();
        assert_eq!(bucket_of(&domains, "localhost:9000"), None);
        assert_eq!(bucket_of(&domains, "mybucket"), None, "no CNAME-style buckets");
        assert_eq!(bucket_of(&domains, "10.0.0.7:9000"), None);
    }

    #[test]
    fn the_reserved_name_of_the_server_is_path_style() {
        let domains = Domains::of(&["s3.example.com".to_string()]).unwrap();
        assert_eq!(bucket_of(&domains, &format!("{SYS_RESERVED_BUCKET}.s3.example.com")), None);
    }

    #[test]
    fn no_domain_no_virtual_host_parser() {
        assert!(Domains::of(&[]).is_none());
    }

    #[test]
    fn bucket_names_follow_the_strict_rules() {
        assert!(StrictNames.validate_bucket_name("my-bucket.1"));
        assert!(!StrictNames.validate_bucket_name("My_Bucket"));
        assert!(!StrictNames.validate_bucket_name("ab"));
    }

    #[test]
    fn the_service_takes_signature_v2_and_five_tib_objects() {
        let snapshot = config().snapshot();
        assert!(snapshot.enable_sig_v2);
        assert_eq!(snapshot.put_object_max_size, Some(5 << 40));
        assert!(snapshot.expected_region.is_none());
    }
}
