//! The vendor-derived identifiers of this crate: the original under the compatibility profile (from the fixture), the same name
//! with the vendor name of the default profile under that one.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use crate::cmd::admin_handlers::{server_command, HEALTH_DATA_TYPE_SRV_CONFIG, HEALTH_DATA_TYPE_SRV_INFO};
use crate::cmd::bootstrap_peer_server::server_system_config::srv_env_key;
use crate::cmd::routers::{METRICS_LEGACY_SURFACE, METRICS_V2_SURFACE, METRICS_V3_SURFACE};

#[test]
fn the_identifiers_follow_the_vendor_profile() {
    vendor_fixture::assert_parity("api", &[
        ("HEALTH_DATA_TYPE_SRV_CONFIG", &HEALTH_DATA_TYPE_SRV_CONFIG),
        ("HEALTH_DATA_TYPE_SRV_INFO", &HEALTH_DATA_TYPE_SRV_INFO),
        ("METRICS_V2_SURFACE", &METRICS_V2_SURFACE),
        ("METRICS_LEGACY_SURFACE", &METRICS_LEGACY_SURFACE),
        ("METRICS_V3_SURFACE", &METRICS_V3_SURFACE),
        ("BOOTSTRAP_ENV_KEY", &srv_env_key::KEY),
    ]);
}

#[test]
fn the_server_command_of_the_vendor_is_recognised_beside_the_product_command() {
    let pattern = server_command(&s3lite_kernel::domain::kernel::vendor::Vendor::new("acme").expect("a name"));
    for line in ["/usr/bin/acme server /data", "s3lite server /data"] {
        let found = pattern.captures(line).unwrap_or_else(|| panic!("{line}"));
        assert_eq!(&found[3], "/data", "{line}");
    }
    assert!(pattern.captures("other server /data").is_none());
}
