//! Items lowered out of `cmd/sigv4_verify/region` so that the crates form a DAG (services split, phase A).

use crate::cmd::GLOBAL_SRV_DEFAULT_REGION;
use s3s_sigv4::{AuthorizationV4, CredentialV4};

/// Whether the region of a request is the one of the site. A site without region takes any, and the old clients that sign
/// for "US" mean the default region.
pub fn region_matches(request_region: &str, site_region: &str) -> bool {
    let alias = |region: &str| if region == "US" { GLOBAL_SRV_DEFAULT_REGION.to_string() } else { region.to_string() };
    site_region.is_empty() || alias(request_region) == alias(site_region)
}
