//! The help texts of the replication metrics depend on whose replication they describe.

use crate::cmd::{
    BUCKET_METRIC_NAMESPACE, CLUSTER_METRIC_NAMESPACE, get_rep_received_bytes_md,
    get_rep_received_operations_md, get_rep_sent_bytes_md,
};
#[test]
fn the_bytes_a_cluster_received_are_replicated_from_a_peer_site_and_the_bytes_a_bucket_received_from_another_bucket() {
    let cluster = get_rep_received_bytes_md(CLUSTER_METRIC_NAMESPACE.get().into());
    assert_eq!(cluster.help, "Total number of bytes replicated to this cluster from site replication peer");
    let bucket = get_rep_received_bytes_md(BUCKET_METRIC_NAMESPACE.get().into());
    assert_eq!(bucket.help, "Total number of bytes replicated to this bucket from another source bucket");
    assert_eq!((cluster.name.as_ref(), bucket.type_.as_ref()), ("received_bytes", "counterMetric"));
}

#[test]
fn the_objects_a_bucket_received_come_from_another_bucket_and_those_of_a_cluster_from_anywhere() {
    assert_eq!(get_rep_received_operations_md(BUCKET_METRIC_NAMESPACE.get().into()).help, "Total number of objects received by this bucket from another source bucket");
    assert_eq!(get_rep_received_operations_md(CLUSTER_METRIC_NAMESPACE.get().into()).help, "Total number of objects received by this cluster");
}

#[test]
fn the_replication_metrics_of_a_namespace_are_named_by_it() {
    for namespace in [std::borrow::Cow::Borrowed(CLUSTER_METRIC_NAMESPACE.get()), std::borrow::Cow::Borrowed(BUCKET_METRIC_NAMESPACE.get())] {
        let sent = get_rep_sent_bytes_md(namespace.clone());
        assert_eq!(s3lite_promkit::fq_name(&sent.namespace, &sent.subsystem, &sent.name), format!("{namespace}_replication_sent_bytes"));
    }
}
