//! The nodes of a cluster must agree on the prefix of the internal metadata keys (the bootstrap verification refuses a node
//! that differs). That a client can never set an internal key is tested with the front of the S3 surface (`s3lite-s3-api`).
use s3lite_api::cmd::get_server_system_cfg;
use s3lite_types::cmd::EndpointServerPools;
use s3lite_kernel::domain::kernel::metaprefix::{MetaPrefix, ENV_INTERNAL_META_PREFIX};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::vendor::Vendor;

#[test]
fn nodes_with_a_different_prefix_do_not_join_and_the_message_names_the_variable() {
    let (eps, sys, vendor) = (EndpointServerPools::default(), SysDirs::standard(), Vendor::default());
    let own = get_server_system_cfg(&eps, &sys, MetaPrefix::S3lite, &vendor);
    let older = get_server_system_cfg(&eps, &sys, upstream(), &vendor);

    assert!(own.diff(&get_server_system_cfg(&eps, &sys, MetaPrefix::S3lite, &vendor)).is_ok(), "same prefix: the nodes join");
    assert!(older.diff(&get_server_system_cfg(&eps, &sys, upstream(), &vendor)).is_ok());
    for (left, right) in [(&own, &older), (&older, &own)] {
        let error = left.diff(right).expect_err("a different prefix must be refused").to_string();
        assert!(error.contains(ENV_INTERNAL_META_PREFIX), "{error}");
    }
    assert!(own.srv_env.contains_key(ENV_INTERNAL_META_PREFIX), "the default is part of the compared settings");
    assert!(!older.srv_env.contains_key(ENV_INTERNAL_META_PREFIX), "an upstream-prefix node sends what an upstream node sends");
}

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> MetaPrefix {
    MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}
