//! What the test asks of the two nodes: objects through one and read through the other, then the calls of the admin API
//! that reach the peer.
use crate::admin::{Node, json_of};
use crate::node::{Cluster, root_password, root_user};
use crate::probe::{http_client, status_of, wait_until};
use crate::server::TempDir;
use crate::{bucket, console, data, metrics, operations};
use s3lite_api::s3_client as s3c;
use s3lite_api::s3_client::pkg::credentials;
use std::time::Duration;

const POLICY: &str = "{\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Allow\",\
    \"Action\":[\"s3:GetObject\"],\"Resource\":[\"arn:aws:s3:::photos/*\"]}]}";

/// A transport that no proxy of the environment sees.
fn direct() -> reqwest::Client {
    let builder = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(120));
    builder.build().expect("a transport")
}

pub fn client(address: &str) -> s3c::Client {
    let creds = credentials::new_static_v4(root_user(), root_password(), "");
    let options = s3c::Options {
        creds,
        region: "us-east-1".to_string(),
        transport: direct(),
        ..Default::default()
    };
    s3c::new(address, options).expect("a client")
}

pub async fn exercise(cluster: &Cluster, directory: &TempDir) {
    let [first, second] = &cluster.addresses;
    ready(cluster).await;
    objects(first, second).await;
    let node = Node { address: first };
    information(&node).await;
    identities(&node, &Node { address: second }).await;
    settings(&node).await;
    maintenance(&node, second).await;
    metrics::scrapes(first).await;
    data::exercise(&node, &Node { address: second }, directory).await;
    console::served(second).await;
}

/// The calls that heal, configure, measure and watch the cluster.
async fn maintenance(node: &Node<'_>, peer: &str) {
    operations::healing(node).await;
    bucket::metadata(node).await;
    operations::keys(node).await;
    operations::speed(node).await;
    operations::streams(node, peer).await;
}

/// Waits until both nodes are alive and one of them makes a bucket.
pub async fn ready(cluster: &Cluster) {
    let http = http_client();
    for address in &cluster.addresses {
        let url = format!("http://{address}/s3lite/health/cluster");
        let healthy = || async { status_of(&http, &url).await == Some(200) };
        wait_until("the node sees the cluster", Duration::from_secs(180), healthy).await;
    }
    let node = Node {
        address: &cluster.addresses[0],
    };
    let made = || async { node.s3("PUT", "/photos", "").await.0 == 200 };
    wait_until("the first bucket is made", Duration::from_secs(120), made).await;
}

/// An object written through one node is read, listed and removed through the other.
async fn objects(first: &str, second: &str) {
    let (writer, reader) = (client(first), client(second));
    let content = vec![7u8; 3 << 20];
    for name in ["album/one", "album/two"] {
        let cursor = std::io::Cursor::new(content.clone());
        let upload = s3c::ObjectUpload::new("photos", name, cursor, content.len() as i64);
        writer
            .put_object(&(), upload, s3c::PutObjectOptions::default())
            .await
            .expect("stored");
    }
    let stat = reader
        .stat_object(&(), "photos", "album/one", s3c::StatObjectOptions::default())
        .await;
    assert_eq!(stat.expect("read through the peer").size, content.len() as i64);
    let buckets = reader.list_buckets(&()).await.expect("listed");
    assert!(buckets.iter().any(|bucket| bucket.name == "photos"));
    reader
        .remove_object(&(), "photos", "album/two", s3c::RemoveObjectOptions::default())
        .await
        .expect("removed");
}

async fn information(node: &Node<'_>) {
    let info = node.done("GET", "/info?metrics=true", "").await;
    assert!(info.contains("drive3"), "{info}");
    node.done("GET", "/storage", "").await;
    let usage = json_of(&node.done("GET", "/usage?capacity=true", "").await);
    assert!(usage["capacity"].as_u64() > Some(0), "{usage}");
    node.done("GET", "/heal-status", "").await;
    locks_and_pools(node).await;
}

async fn locks_and_pools(node: &Node<'_>) {
    node.done("GET", "/locks?count=5&stale=true", "").await;
    node.done("DELETE", "/locks?paths=photos/album", "").await;
    // drives listed one by one make a pool the pool calls do not serve
    refused(node, "/pools", 501, "not implemented").await;
    assert_eq!(node.done("GET", "/tier-stats", "").await.trim(), "[]");
    refused(node, "/rebalance", 404, "Pool rebalance is not started").await;
}

async fn refused(node: &Node<'_>, target: &str, status: u16, words: &str) {
    let (answered, text) = node.call("GET", target, "").await;
    assert_eq!(answered, status, "{target}: {text}");
    assert!(text.contains(words), "{target}: {text}");
}

/// Users, groups, policies and service accounts made on one node are known on the other.
async fn identities(node: &Node<'_>, peer: &Node<'_>) {
    let user = "{\"secretKey\":\"alice-secret-key-1\",\"status\":\"enabled\"}";
    node.done("PUT", "/users/alice", user).await;
    node.done("PUT", "/policies/viewer", POLICY).await;
    node.done(
        "PUT",
        "/policy-mappings?policyName=viewer&userOrGroup=alice&isGroup=false",
        "",
    )
    .await;
    node.done(
        "PUT",
        "/groups/crew/members",
        "{\"group\":\"crew\",\"members\":[\"alice\"]}",
    )
    .await;
    node.done("PUT", "/groups/crew/status?status=disabled", "").await;
    let account = "{\"accessKey\":\"alicejob1\",\"secretKey\":\"service-secret-key-1\",\"targetUser\":\"alice\"}";
    node.done("PUT", "/service-accounts", account).await;
    let listed = peer.done("GET", "/users", "").await;
    assert!(listed.contains("alice"), "{listed}");
    remove_identities(node).await;
}

async fn remove_identities(node: &Node<'_>) {
    node.done("DELETE", "/service-accounts/alicejob1", "").await;
    node.done("PUT", "/users/alice/status?status=disabled", "").await;
    node.done(
        "PUT",
        "/groups/crew/members",
        "{\"group\":\"crew\",\"members\":[\"alice\"],\"isRemove\":true}",
    )
    .await;
    node.done("DELETE", "/users/alice", "").await;
    node.done("DELETE", "/policies/viewer", "").await;
}

async fn settings(node: &Node<'_>) {
    node.done("PUT", "/config/kv", "scanner speed=slow").await;
    node.done("DELETE", "/config/kv", "scanner speed").await;
    let quota = "{\"quota\":1048576,\"size\":1048576,\"quotatype\":\"hard\"}";
    node.done("PUT", "/buckets/photos/quota", quota).await;
    node.done("GET", "/buckets/photos/quota", "").await;
    node.done("GET", "/bucket-metadata", "").await;
    node.done("POST", "/service/freeze", "").await;
    node.done("POST", "/service/unfreeze", "").await;
    node.done("POST", "/service/restart?dry-run=true", "").await;
}
