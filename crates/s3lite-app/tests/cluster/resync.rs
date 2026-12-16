//! The resync of one site to the other, run to its end and canceled.

use crate::admin::{Node, json_of, lines_of};
use crate::probe::wait_until;
use serde_json::{Value, json};
use std::time::Duration;

/// A resync of the other site that runs to its end leaves nothing to cancel. A second one is cancelled while it runs:
/// the other site is stopped right after the start, so the resync of the objects cannot end.
pub async fn resync(node: &Node<'_>, other: &str, peer: u32) {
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
