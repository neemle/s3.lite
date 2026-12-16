//! Site replication between two deployments: it is set up, buckets, objects and identities reach the other site, the
//! replication calls of a bucket answer for it, and it is removed again.
use crate::admin::Node;
use crate::calls::client;
use crate::node::Cluster;
use crate::probe::{http_client, status_of, wait_until};
use crate::server::{ROOT_PASSWORD, ROOT_USER};
use s3lite_api::s3_client as s3c;
use serde_json::{Value, json};
use std::time::Duration;

pub async fn exercise(cluster: &Cluster) {
    let [first, second] = &cluster.addresses;
    alive(cluster).await;
    let (node, peer) = (Node { address: first }, Node { address: second });
    join(&node, cluster).await;
    accounts(&node, &peer).await;
    replicate(&node, &peer, cluster).await;
    bucket_reports(&node).await;
    site_reports(&node).await;
    leave(&node).await;
}

async fn alive(cluster: &Cluster) {
    let http = http_client();
    for address in &cluster.addresses {
        let url = format!("http://{address}/s3lite/health/ready");
        let healthy = || async { status_of(&http, &url).await == Some(200) };
        wait_until("the site is ready", Duration::from_secs(180), healthy).await;
        let s3 = client(address);
        let up = || async { s3.list_buckets(&()).await.is_ok() };
        wait_until("the site lists its buckets", Duration::from_secs(120), up).await;
    }
}

fn site(name: &str, address: &str) -> Value {
    json!({"name": name, "endpoints": format!("http://{address}"), "accessKey": ROOT_USER, "secretKey": ROOT_PASSWORD})
}

async fn join(node: &Node<'_>, cluster: &Cluster) {
    let [first, second] = &cluster.addresses;
    let sites = json!([site("one", first), site("two", second)]).to_string();
    let added = node.done("PUT", "/site-replication", &sites).await;
    assert!(added.contains("success"), "{added}");
}

/// Both sites hold the account they replicate with; a bucket made before that reaches the other site only when the
/// sites are healed.
async fn accounts(node: &Node<'_>, peer: &Node<'_>) {
    for site in [node, peer] {
        let held = || async { site.call("GET", "/service-accounts/site-replicator-0", "").await.0 == 200 };
        wait_until("the site holds the replication account", Duration::from_secs(120), held).await;
    }
}

/// A bucket, an object and a user of one site appear on the other.
async fn replicate(node: &Node<'_>, peer: &Node<'_>, cluster: &Cluster) {
    mirrored_bucket(node, peer).await;
    mirrored_object(cluster).await;
    share_identities(node, peer).await;
}

async fn mirrored_bucket(node: &Node<'_>, peer: &Node<'_>) {
    assert_eq!(node.s3("PUT", "/shared", "").await, 200, "a bucket");
    let mirrored = || async { peer.s3("HEAD", "/shared", "").await == 200 };
    wait_until(
        "the bucket is made on the other site",
        Duration::from_secs(120),
        mirrored,
    )
    .await;
}

/// An object written to the first site is found on the second.
async fn mirrored_object(cluster: &Cluster) {
    let [first, second] = &cluster.addresses;
    let (writer, reader) = (client(first), client(second));
    let content = b"replicated".to_vec();
    let upload = s3c::ObjectUpload::new(
        "shared",
        "note",
        std::io::Cursor::new(content.clone()),
        content.len() as i64,
    );
    writer
        .put_object(&(), upload, s3c::PutObjectOptions::default())
        .await
        .expect("stored");
    let there = || async {
        reader
            .stat_object(&(), "shared", "note", s3c::StatObjectOptions::default())
            .await
            .is_ok()
    };
    wait_until("the object reaches the other site", Duration::from_secs(120), there).await;
}

/// A user, a group and a quota of one site; the user appears on the other.
async fn share_identities(node: &Node<'_>, peer: &Node<'_>) {
    let user = "{\"secretKey\":\"alice-secret-key-1\",\"status\":\"enabled\"}";
    node.done("PUT", "/users/alice", user).await;
    let known = || async { peer.call("GET", "/users/alice", "").await.0 == 200 };
    wait_until("the user reaches the other site", Duration::from_secs(120), known).await;
    node.done(
        "PUT",
        "/groups/crew/members",
        "{\"group\":\"crew\",\"members\":[\"alice\"]}",
    )
    .await;
    let quota = "{\"quota\":1048576,\"size\":1048576,\"quotatype\":\"hard\"}";
    node.done("PUT", "/buckets/shared/quota", quota).await;
}

async fn bucket_reports(node: &Node<'_>) {
    let targets = node.done("GET", "/buckets/shared/replication-targets", "").await;
    assert!(targets.contains("arn"), "{targets}");
    node.done("GET", "/buckets/shared/replication/metrics", "").await;
    node.call("GET", "/buckets/shared/replication/check", "").await;
    node.streamed("POST", "/buckets/shared/replication/diff?verbose=true")
        .await;
    node.streamed("GET", "/buckets/shared/replication/mrf").await;
    reset_and_remove(node, &targets).await;
}

async fn reset_and_remove(node: &Node<'_>, targets: &str) {
    let items: Value = serde_json::from_str(targets).expect("the targets");
    let arn = items[0]["arn"].as_str().unwrap_or_default();
    node.call("PUT", &format!("/buckets/shared/replication/reset?arn={arn}"), "")
        .await;
    node.call(
        "GET",
        &format!("/buckets/shared/replication/reset-status?arn={arn}"),
        "",
    )
    .await;
    node.call("DELETE", &format!("/buckets/shared/replication-targets?arn={arn}"), "")
        .await;
    node.done("GET", "/bucket-metadata", "").await;
}

async fn site_reports(node: &Node<'_>) {
    let info = node.done("GET", "/site-replication", "").await;
    let info: Value = serde_json::from_str(&info).expect("the sites");
    let other = info["sites"]
        .as_array()
        .and_then(|sites| sites.iter().find(|site| site["name"] == "two"));
    let other = other.expect("the other site").to_string();
    let flags = "buckets=true&users=true&groups=true&policies=true&metrics=true&ilm-expiry-rules=true";
    node.done("GET", &format!("/site-replication/status?{flags}"), "").await;
    node.done("GET", "/site-replication/status?entity=bucket&entityvalue=shared", "")
        .await;
    node.call("PUT", "/site-replication/edit?enableILMExpiryReplication=true", &other)
        .await;
    node.call("PUT", "/site-replication/edit", &other).await;
    node.call("POST", "/site-replication/resync/start", &other).await;
    node.call("POST", "/site-replication/resync/cancel", &other).await;
    node.streamed("POST", "/speedtest/site?duration=1s").await;
}

async fn leave(node: &Node<'_>) {
    let request = "{\"requestingDepID\":\"\",\"sites\":[],\"all\":true}";
    node.done("DELETE", "/site-replication", request).await;
}
