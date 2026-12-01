use crate::iam_sys::test_support::app_with_memory_iam;
use crate::iam_replication_protocol::IAMStoreSysIamReplicationProtocol1;

#[tokio::test]
async fn the_revision_status_names_the_node_whose_store_it_reports() {
    let (app, iam) = app_with_memory_iam().await;
    let store = iam.store();

    *app.cells.rt.local_node_name.write() = "node-a:9000".to_owned();
    let status = store.iam_revision_status();
    assert_eq!(status.node, "node-a:9000", "a peer must see which node wrote the revision");
    assert!(!status.instance.is_empty() && !status.digest.is_empty());

    *app.cells.rt.local_node_name.write() = String::new();
    assert_eq!(store.iam_revision_status().node, "local", "an unnamed node still identifies itself");
}
