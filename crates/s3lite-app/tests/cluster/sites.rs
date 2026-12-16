//! Site replication between two deployments: it is set up, buckets, objects and identities reach the other site, the
//! replication calls of a bucket answer for it, and it is removed again.
use crate::admin::{Node, json_of, lines_of};
use crate::calls::client;
use crate::node::{Cluster, root_password, root_user};
use crate::probe::{http_client, status_of, wait_until};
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
    bucket_reports(&node, second).await;
    site_reports(&node, cluster).await;
    leave(&node).await;
}

async fn alive(cluster: &Cluster) {
    let http = http_client();
    for address in &cluster.addresses {
        let url = format!("http://{address}/s3lite/health/cluster");
        let healthy = || async { status_of(&http, &url).await == Some(200) };
        wait_until("the site is ready", Duration::from_secs(180), healthy).await;
        let s3 = client(address);
        let up = || async { s3.list_buckets(&()).await.is_ok() };
        wait_until("the site lists its buckets", Duration::from_secs(120), up).await;
    }
}

fn site(name: &str, address: &str) -> Value {
    json!({"name": name, "endpoints": format!("http://{address}"), "accessKey": root_user(), "secretKey": root_password()})
}

async fn join(node: &Node<'_>, cluster: &Cluster) {
    let [first, second] = &cluster.addresses;
    let sites = json!([site("one", first), site("two", second)]).to_string();
    let added = json_of(&node.done("PUT", "/site-replication", &sites).await);
    assert_eq!(added["success"], true, "{added}");
    assert_eq!(
        added["status"],
        "Requested sites were configured for replication successfully."
    );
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
    node.s3_done(200, "PUT", "/shared", "").await;
    let mirrored = || async { peer.s3("HEAD", "/shared", "").await.0 == 200 };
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

async fn bucket_reports(node: &Node<'_>, other: &str) {
    let arn = replication_target(node, other).await;
    replicated(node, &arn).await;
    let check = node.call("GET", "/buckets/shared/replication/check", "").await;
    assert_eq!(check, (200, String::new()));
    let waiting = node.finished("GET", "/buckets/shared/replication/mrf").await;
    assert_eq!(waiting.trim(), "", "nothing waits for a retry");
    reset_and_remove(node, &arn).await;
}

/// The ARN of the one replication target of the bucket, which is the other site.
async fn replication_target(node: &Node<'_>, other: &str) -> String {
    let targets = json_of(&node.done("GET", "/buckets/shared/replication-targets", "").await);
    let target = &targets[0];
    assert_eq!(target["sourcebucket"], "shared", "{targets}");
    assert_eq!(target["targetbucket"], "shared", "{targets}");
    assert_eq!(target["endpoint"], other, "{targets}");
    let arn = target["arn"].as_str().expect("the arn of the target").to_string();
    assert!(arn.starts_with("arn:s3lite:replication::"), "{arn}");
    arn
}

/// The difference listing and the metrics of the bucket both count the one object as replicated.
async fn replicated(node: &Node<'_>, arn: &str) {
    let completed = || async {
        let diff = node
            .finished("POST", "/buckets/shared/replication/diff?verbose=true")
            .await;
        lines_of(&diff)
            .iter()
            .any(|entry| entry["object"] == "note" && entry["targets"][arn]["rStatus"] == "COMPLETED")
    };
    wait_until("the object shows as replicated", Duration::from_secs(120), completed).await;
    let counted = || async {
        let metrics = json_of(&node.done("GET", "/buckets/shared/replication/metrics", "").await);
        let stats = &metrics["currStats"]["Stats"][arn];
        stats["replicationCount"] == 1 && stats["completedReplicationSize"] == 10
    };
    wait_until("the metrics count the object", Duration::from_secs(120), counted).await;
}

/// A resync of the target runs to its end; the target stays, since the replication rules of the bucket use it.
async fn reset_and_remove(node: &Node<'_>, arn: &str) {
    let reset = format!("/buckets/shared/replication/reset?arn={arn}");
    let reset = json_of(&node.done("PUT", &reset, "").await);
    assert_eq!(reset["target"][0]["arn"], arn, "{reset}");
    let id = reset["target"][0]["resetid"].as_str().expect("the id of the resync");
    let status = format!("/buckets/shared/replication/reset-status?arn={arn}");
    let ended = || async {
        let report = json_of(&node.done("GET", &status, "").await);
        report["target"][0]["resetid"] == id && report["target"][0]["resyncStatus"] == "Completed"
    };
    wait_until("the resync of the target ends", Duration::from_secs(120), ended).await;
    let target = format!("/buckets/shared/replication-targets?arn={arn}");
    let (code, refusal) = node.call("DELETE", &target, "").await;
    assert_eq!(code, 400, "{refusal}");
    assert!(refusal.contains("in use by an existing configuration"), "{refusal}");
}

async fn site_reports(node: &Node<'_>, cluster: &Cluster) {
    let info = json_of(&node.done("GET", "/site-replication", "").await);
    assert_eq!(info["enabled"], true, "{info}");
    assert_eq!(info["serviceAccountAccessKey"], "site-replicator-0", "{info}");
    let other = info["sites"]
        .as_array()
        .and_then(|sites| sites.iter().find(|site| site["name"] == "two"));
    let other = other.expect("the other site").to_string();
    site_status(node).await;
    refused_edits(node, &other).await;
    resync(node, &other, cluster.second_process()).await;
    speed_between_sites(node, cluster).await;
}

async fn site_status(node: &Node<'_>) {
    let flags = "buckets=true&users=true&groups=true&policies=true&metrics=true&ilm-expiry-rules=true";
    let all = json_of(&node.done("GET", &format!("/site-replication/status?{flags}"), "").await);
    assert_eq!(all["Enabled"], true, "{all}");
    assert_eq!(all["MaxBuckets"], 1, "{all}");
    assert_eq!(all["MaxUsers"], 1, "{all}");
    assert_eq!(all["Sites"].as_object().map(serde_json::Map::len), Some(2), "{all}");
    let one = "/site-replication/status?entity=bucket&entityvalue=shared";
    let bucket = json_of(&node.done("GET", one, "").await);
    assert_eq!(bucket["MaxBuckets"], 1, "{bucket}");
}

/// An edit that changes nothing is refused.
async fn refused_edits(node: &Node<'_>, other: &str) {
    for target in [
        "/site-replication/edit?enableILMExpiryReplication=true",
        "/site-replication/edit",
    ] {
        let (code, refusal) = node.call("PUT", target, other).await;
        assert_eq!(code, 400, "{target}: {refusal}");
        assert!(refusal.contains("already configured in site replication"), "{refusal}");
    }
}

/// A resync of the other site that runs to its end leaves nothing to cancel. A second one is cancelled while it runs:
/// the other site is stopped right after the start, so the resync of the objects cannot end.
async fn resync(node: &Node<'_>, other: &str, peer: u32) {
    for number in 0..500 {
        node.s3_done(200, "PUT", &format!("/shared/resync-{number}"), "resync")
            .await;
    }
    let first = started(node, other).await;
    completed(node, other, &first).await;
    refused_cancel(node, other, "no resync in progress").await;
    canceled_while_running(node, other, peer).await;
}

/// A second resync is canceled while its peer is stopped, so that it does not end meanwhile; the cancel waits on the
/// peer, which goes on before the node gives up writing the reply. A resync of objects that are all there already can
/// still end before the peer is stopped, and then the cancel is refused.
async fn canceled_while_running(node: &Node<'_>, other: &str, peer: u32) {
    let id = started(node, other).await;
    signal(peer, "-STOP");
    let resumed = async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        signal(peer, "-CONT");
    };
    let cancel = node.call("POST", "/site-replication/resync/cancel", other);
    let ((code, reply), ()) = tokio::join!(cancel, resumed);
    let reply = json_of(&reply);
    match code {
        200 => canceled(node, other, &reply, &id).await,
        _ => ended_first(node, other, (code, &reply), &id).await,
    }
}

async fn canceled(node: &Node<'_>, other: &str, reply: &Value, id: &Value) {
    assert_eq!((&reply["status"], &reply["id"]), (&json!("Canceled"), id), "{reply}");
    refused_cancel(node, other, "site replication resync is already canceled").await;
}

async fn ended_first(node: &Node<'_>, other: &str, (code, reply): (u16, &Value), id: &Value) {
    assert_eq!(code, 400, "{reply}");
    assert_eq!(reply["error"], refusal_of("no resync in progress"), "{reply}");
    completed(node, other, id).await;
}

/// The id of a resync that has just started.
async fn started(node: &Node<'_>, other: &str) -> Value {
    let reply = json_of(&node.done("POST", "/site-replication/resync/start", other).await);
    assert_eq!(reply["op"], "start", "{reply}");
    assert_eq!(reply["status"], "Ongoing", "{reply}");
    reply["id"].clone()
}

fn signal(process: u32, name: &str) {
    let sent = std::process::Command::new("kill")
        .args([name, &process.to_string()])
        .status();
    assert!(sent.expect("kill").success(), "{name} {process}");
}

/// The report of the resync of the other site: that very resync ran to its end.
async fn completed(node: &Node<'_>, other: &str, id: &Value) {
    let deployment = json_of(other)["deploymentID"].as_str().unwrap_or_default().to_string();
    // the site resync metrics alone, one sample
    let target = format!("/metrics?types=16&n=1&by-depID={deployment}");
    let ended = || async {
        let samples = lines_of(&node.finished("GET", &target).await);
        let report = &samples.last().expect("a sample")["aggregated"]["siteResync"];
        report["resyncID"] == *id && report["resyncStatus"] == "Completed"
    };
    wait_until("the resync of the site ends", Duration::from_secs(120), ended).await;
}

fn refusal_of(cause: &str) -> String {
    format!("Invalid site-replication request ({cause})")
}

async fn refused_cancel(node: &Node<'_>, other: &str, cause: &str) {
    let (code, reply) = node.call("POST", "/site-replication/resync/cancel", other).await;
    assert_eq!(code, 400, "{reply}");
    assert_eq!(json_of(&reply)["error"], refusal_of(cause), "{reply}");
}

async fn speed_between_sites(node: &Node<'_>, cluster: &Cluster) {
    let report = json_of(&node.finished("POST", "/speedtest/site?duration=1s").await);
    let nodes = report["nodeResults"].as_array().expect("the results");
    for address in &cluster.addresses {
        let endpoint = format!("http://{address}");
        let measured = nodes.iter().find(|result| result["endpoint"] == endpoint.as_str());
        let sent = measured.and_then(|result| result["tx"].as_u64());
        assert!(sent > Some(0), "{report}");
    }
}

async fn leave(node: &Node<'_>) {
    let request = "{\"requestingDepID\":\"\",\"sites\":[],\"all\":true}";
    let removed = json_of(&node.done("DELETE", "/site-replication", request).await);
    let expected = "Requested site(s) were removed from cluster replication successfully.";
    assert_eq!(removed["status"], expected, "{removed}");
    let info = json_of(&node.done("GET", "/site-replication", "").await);
    assert_eq!(info["enabled"], false, "{info}");
}
