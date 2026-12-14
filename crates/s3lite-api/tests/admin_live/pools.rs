//! The pools of a server: their status, decommission and rebalance.
use crate::support::{Admin, Call};

fn decommission(method: &'static str, pool: &'static str) -> Call<'static> {
    Call::admin(method, &format!("/pools/{pool}/decommission")).query("by-id", "true")
}

async fn pool_status(admin: &Admin, pool: &'static str) -> crate::support::Reply {
    admin
        .send(Call::admin("GET", &format!("/pools/{pool}")).query("by-id", "true"))
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pools_are_listed_and_described() {
    let admin = Admin::start_pools("pools-status").await;
    let pools = admin.get("/pools").await.done().json();
    assert_eq!(pools.as_array().map(Vec::len), Some(2), "{pools}");
    pool_status(&admin, "1").await.done();
    pool_status(&admin, "7").await.refused(400);
    assert!(admin.get("/pools/nosuchpool").await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_only_pool_of_a_server_can_not_be_drained_or_rebalanced() {
    let admin = Admin::start("pools-single").await;
    let start = admin.send(decommission("POST", "0")).await;
    assert!(start.status >= 400, "{}", start.text());
    let rebalance = admin.send(Call::admin("POST", "/rebalance")).await;
    assert!(rebalance.status >= 400, "{}", rebalance.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_is_started_and_cancelled() {
    let admin = Admin::start_pools("pools-decommission").await;
    for pool in ["9", "x"] {
        let reply = admin.send(decommission("POST", "0").query("pool", pool)).await;
        assert!(reply.status >= 400, "{}", reply.text());
    }
    assert!(admin.send(decommission("DELETE", "9")).await.status >= 400);
    assert!(
        admin.send(decommission("DELETE", "1")).await.status >= 400,
        "none is running"
    );
    admin.send(decommission("POST", "1")).await.done();
    pool_status(&admin, "1").await.done();
    admin.send(decommission("DELETE", "1")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_is_started_reported_and_stopped() {
    let admin = Admin::start_pools("pools-rebalance").await;
    assert!(admin.get("/rebalance").await.status >= 400, "none was started");
    admin.server.make_bucket("photos").await;
    let started = admin.send(Call::admin("POST", "/rebalance")).await.done().json();
    assert!(started["id"].is_string(), "{started}");
    let status = admin.get("/rebalance").await.done().json();
    assert_eq!(status["ID"], started["id"], "{status}");
    admin.send(Call::admin("DELETE", "/rebalance")).await.done();
    admin.get("/rebalance").await.done();
}
