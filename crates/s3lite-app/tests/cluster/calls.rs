//! What the test asks of the two nodes: objects through one and read through the other, then the calls of the admin API
//! that reach the peer.
use crate::admin::Node;
use crate::node::Cluster;
use crate::probe::{http_client, status_of, wait_until};
use crate::server::{ROOT_PASSWORD, ROOT_USER};
use s3lite_api::s3_client as s3c;
use s3lite_api::s3_client::pkg::credentials;
use std::time::Duration;

const POLICY: &str = "{\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Allow\",\
    \"Action\":[\"s3:GetObject\"],\"Resource\":[\"arn:aws:s3:::photos/*\"]}]}";

pub fn client(address: &str) -> s3c::Client {
    let creds = credentials::new_static_v4(ROOT_USER, ROOT_PASSWORD, "");
    let options = s3c::Options {
        creds,
        region: "us-east-1".to_string(),
        transport: (),
        ..Default::default()
    };
    s3c::new(address, options).expect("a client")
}

pub async fn exercise(cluster: &Cluster) {
    let [first, second] = &cluster.addresses;
    ready(cluster).await;
    objects(first, second).await;
    let node = Node { address: first };
    information(&node).await;
    identities(&node, &Node { address: second }).await;
    settings(&node).await;
    maintenance(&node).await;
    scrapes(first).await;
}

/// The calls that heal, configure, measure and watch the cluster.
async fn maintenance(node: &Node<'_>) {
    healing(node).await;
    metadata(node).await;
    keys(node).await;
    speed(node).await;
    streams(node).await;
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
    let made = || async { node.s3("PUT", "/photos", "").await == 200 };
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
    node.call("GET", "/usage?capacity=true", "").await;
    node.done("GET", "/heal-status", "").await;
    locks_and_pools(node).await;
}

async fn locks_and_pools(node: &Node<'_>) {
    node.done("GET", "/locks?count=5&stale=true", "").await;
    node.done("DELETE", "/locks?paths=photos/album", "").await;
    node.call("GET", "/pools", "").await;
    node.call("GET", "/tier-stats", "").await;
    node.call("GET", "/rebalance", "").await;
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

async fn healing(node: &Node<'_>) {
    let options = "{\"recursive\":true,\"dryRun\":false}";
    let started = node.done("POST", "/heal/photos", options).await;
    assert!(started.contains("clientToken"), "{started}");
    node.done("POST", "/heal/photos?forceStart=true", options).await;
    node.call("POST", "/heal/photos?forceStop=true", options).await;
}

async fn speed(node: &Node<'_>) {
    for target in [
        "/speedtest/drive?blocksize=4096&filesize=8192",
        "/speedtest/net?duration=1s",
        "/speedtest/object?size=4096&concurrent=2&duration=1s",
        "/speedtest/object?size=4096&concurrent=2&duration=1s&autotune=true",
    ] {
        let (status, text) = node.streamed("POST", target).await;
        assert_eq!(status, 200, "{target}: {text}");
    }
    let (status, text) = node.call("POST", "/speedtest/site", "").await;
    assert!(status >= 400, "{text}");
}

async fn streams(node: &Node<'_>) {
    for target in [
        "/trace?s3=true&internal=true&storage=true&os=true&bootstrap=true",
        "/log?limit=20&logType=all",
        "/metrics?n=2&interval=1s&by-disk=true&by-host=true",
        "/health-info?syscpu=true&sysdrivehw=true&sysmem=true&sysosinfo=true&sysprocess=true&deadline=30s",
    ] {
        let (status, text) = node.streamed("GET", target).await;
        assert_eq!(status, 200, "{target}: {text}");
    }
}

/// A bucket with every configuration it can have by itself, whose metadata is exported and imported.
async fn metadata(node: &Node<'_>) {
    assert_eq!(node.s3("PUT", "/vault", "").await, 200, "a bucket");
    let versioning = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
    assert_eq!(node.s3("PUT", "/vault?versioning", versioning).await, 200);
    let tags = "<Tagging><TagSet><Tag><Key>team</Key><Value>a</Value></Tag></TagSet></Tagging>";
    node.s3("PUT", "/vault?tagging", tags).await;
    let policy = "{\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Allow\",\"Principal\":{\"AWS\":[\"*\"]},\
        \"Action\":[\"s3:GetObject\"],\"Resource\":[\"arn:aws:s3:::vault/*\"]}]}";
    node.s3("PUT", "/vault?policy", policy).await;
    rules(node).await;
    node.round_trip_metadata().await;
    for query in ["versioning", "tagging", "policy", "lifecycle", "encryption", "notification"] {
        node.s3("GET", &format!("/vault?{query}"), "").await;
    }
    node.call("GET", "/buckets/vault/quota", "").await;
}

/// The lifecycle, encryption, notification and quota settings of the bucket.
async fn rules(node: &Node<'_>) {
    let expiry = "<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter>\
        <Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
    node.s3("PUT", "/vault?lifecycle", expiry).await;
    let encryption = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256\
        </SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
    node.s3("PUT", "/vault?encryption", encryption).await;
    node.s3(
        "PUT",
        "/vault?notification",
        "<NotificationConfiguration></NotificationConfiguration>",
    )
    .await;
    let quota = "{\"quota\":1048576,\"size\":1048576,\"quotatype\":\"hard\"}";
    node.done("PUT", "/buckets/vault/quota", quota).await;
}

/// The key service of the server, which has one static key.
async fn keys(node: &Node<'_>) {
    for target in ["/kms/status", "/kms/version", "/kms/keys/test-key/status"] {
        node.done("GET", target, "").await;
    }
    // a static key lists no APIs of a key service
    node.call("GET", "/kms/apis", "").await;
    node.call("GET", "/kms/metrics", "").await;
    node.call("GET", "/kms/keys?pattern=*", "").await;
    node.call("POST", "/kms/keys/another-key", "").await;
}

/// The metrics endpoints of a node, which are public here.
async fn scrapes(address: &str) {
    let http = http_client();
    for path in [
        "/s3lite/prometheus/metrics",
        "/s3lite/v2/metrics/cluster",
        "/s3lite/v2/metrics/node",
        "/s3lite/v2/metrics/bucket",
        "/s3lite/v2/metrics/resource",
        "/s3lite/metrics/v3",
        "/s3lite/metrics/v3?list",
    ] {
        let status = status_of(&http, &format!("http://{address}{path}")).await;
        assert_eq!(status, Some(200), "{path}");
    }
}
