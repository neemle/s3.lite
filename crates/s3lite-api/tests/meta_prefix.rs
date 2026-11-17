//! The nodes of a cluster must agree on the prefix of the internal metadata keys (the bootstrap verification refuses a node
//! that differs). That a client can never set an internal key is tested with the front of the S3 surface (`s3lite-s3-api`).
use s3lite_api::cmd::getServerSystemCfg;
use s3lite_types::cmd::EndpointServerPools;
use s3lite_kernel::domain::kernel::metaprefix::{MetaPrefix, ENV_INTERNAL_META_PREFIX};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

#[test]
fn nodes_with_a_different_prefix_do_not_join_and_the_message_names_the_variable() {
    let (eps, sys) = (EndpointServerPools::default(), SysDirs::standard());
    let own = getServerSystemCfg(&eps, &sys, MetaPrefix::S3lite);
    let upstream = getServerSystemCfg(&eps, &sys, MetaPrefix::Upstream);

    assert!(own.Diff(&getServerSystemCfg(&eps, &sys, MetaPrefix::S3lite)).is_ok(), "same prefix: the nodes join");
    assert!(upstream.Diff(&getServerSystemCfg(&eps, &sys, MetaPrefix::Upstream)).is_ok());
    for (a, b) in [(&own, &upstream), (&upstream, &own)] {
        let err = a.Diff(b).expect_err("a different prefix must be refused").to_string();
        assert!(err.contains(ENV_INTERNAL_META_PREFIX), "{err}");
    }
    assert!(own.SrvEnv.contains_key(ENV_INTERNAL_META_PREFIX), "the default is part of the compared settings");
    assert!(!upstream.SrvEnv.contains_key(ENV_INTERNAL_META_PREFIX), "an upstream-prefix node sends what an upstream node sends");
}
