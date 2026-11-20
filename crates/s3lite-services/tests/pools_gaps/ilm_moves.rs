//! What ILM does with a version that a pool gives up: the rules are judged with the versions of all pools, so a rule that
//! would expire the version of one pool does not apply to a version whose object has newer versions elsewhere, and the
//! latest version of a versioned object is moved, because an expiry only adds a marker on top of it.
use crate::fixture::{Cluster, V1, V2};
use std::future::Future;
use std::pin::Pin;

const DAY: u64 = 24 * 3600;

type Drain = for<'a> fn(&'a Cluster) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;

fn by_decommission(cluster: &Cluster) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
    Box::pin(crate::decom::drain(cluster))
}

fn by_rebalance(cluster: &Cluster) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
    Box::pin(crate::rebalance::drain(cluster))
}

const DRAINS: [(&str, Drain); 2] = [("decommission", by_decommission), ("rebalance", by_rebalance)];

const EXPIRE_ALL_VERSIONS: &str = r#"<LifecycleConfiguration><Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>"#;
const EXPIRE_CURRENT: &str = r#"<LifecycleConfiguration><Rule><ID>current</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_expires_an_object_does_not_expire_the_version_of_an_object_that_has_a_newer_version_in_another_pool() {
    for (name, drain) in DRAINS {
        let cluster = Cluster::start(&format!("pg-ilm-newer-{name}"), 2).await;
        cluster.set_lifecycle(EXPIRE_ALL_VERSIONS).await;
        cluster.put_version(0, "o", V1, 20 * DAY).await;
        cluster.put_version(1, "o", V2, 10).await;

        assert!(drain(&cluster).await, "{name} ends well");

        assert!(cluster.holds(1, "o", V1).await && cluster.holds(1, "o", V2).await, "{name}: the version is moved, not expired");
        assert!(!cluster.has_entry(0, "o"), "{name}: the pool keeps nothing");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_latest_version_of_a_versioned_object_that_a_rule_expires_is_moved() {
    for (name, drain) in DRAINS {
        let cluster = Cluster::start(&format!("pg-ilm-latest-{name}"), 2).await;
        cluster.set_lifecycle(EXPIRE_CURRENT).await;
        cluster.put_version(0, "o", V1, 20 * DAY).await;

        assert!(drain(&cluster).await, "{name} ends well");

        assert!(cluster.holds(1, "o", V1).await && !cluster.has_entry(0, "o"), "{name}: expiring it would only add a marker, so it moves like any version");
    }
}
