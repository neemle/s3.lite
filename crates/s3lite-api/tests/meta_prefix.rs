//! The prefix of internal metadata keys at the API boundary: a client can never set an internal key (either spelling of the
//! prefix is refused), and the nodes of a cluster must agree on the configured prefix (the bootstrap verification refuses
//! a node that differs).
use s3lite_api::cmd::{containsReservedMetadata, getServerSystemCfg};
use s3lite_types::cmd::EndpointServerPools;
use s3lite_kernel::domain::kernel::metaprefix::{MetaPrefix, ENV_INTERNAL_META_PREFIX};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

fn headers_with(key: &str) -> s3lite_api::vendor::net_http::Header {
    let mut r = s3lite_api::vendor::net_http::NewRequest("PUT", "http://host/bucket/object", Vec::new()).unwrap();
    r.Header.Set(key, "x");
    r.Header
}

#[test]
fn a_client_cannot_set_internal_keys_under_either_prefix() {
    for key in [
        "X-S3lite-Internal-Server-Side-Encryption-Context",
        "x-s3lite-internal-compression",
        "X-Minio-Internal-Server-Side-Encryption-Context",
        "x-minio-internal-compression",
        "X-MINIO-INTERNAL-actual-size",
    ] {
        assert!(containsReservedMetadata(&headers_with(key)), "{key} must be refused");
    }
    for key in ["X-Amz-Meta-Color", "X-Amz-Meta-X-Minio-Internal-Color", "Content-Type", "X-Minio-Replication-Actual-Object-Size"] {
        assert!(!containsReservedMetadata(&headers_with(key)), "{key} is an ordinary header");
    }
}

#[test]
fn the_replication_headers_of_an_upstream_peer_are_not_refused() {
    // the SSE headers a replication peer sends name the internal key; either spelling of it passes
    assert!(!containsReservedMetadata(&headers_with("X-Minio-Internal-Server-Side-Encryption-Sealed-Key")));
    assert!(!containsReservedMetadata(&headers_with("X-S3lite-Internal-Server-Side-Encryption-Sealed-Key")));
}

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
