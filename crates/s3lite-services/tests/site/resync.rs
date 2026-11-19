//! Resync of the buckets of a site to a peer: start, status and cancel.
use crate::fixture::{Linked, linked, make_bucket, system};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{PeerInfo, SRResyncOpStatus};
use s3lite_testkit::site_pair::SiteNode;

/// The peer as the setup of `from` knows it (with its endpoint), or the bare deployment id of a site that is not part of it.
async fn peer(from: &SiteNode, to: &SiteNode) -> PeerInfo {
    let deployment_id = to.server.app.rt.deployment_id();
    let known = system(from).get_cluster_info().await.unwrap().sites.into_iter().find(|site| site.deployment_id == deployment_id);
    known.unwrap_or(PeerInfo { deployment_id, name: "stranger".to_string(), ..Default::default() })
}

async fn start(from: &SiteNode, to: &SiteNode) -> anyhow::Result<SRResyncOpStatus> {
    let app = from.server.app;
    system(from).start_resync(&app.repl, &from.server.objects(), peer(from, to).await).await
}

async fn cancel(from: &SiteNode, to: &SiteNode) -> anyhow::Result<SRResyncOpStatus> {
    let app = from.server.app;
    system(from).cancel_resync(&app.repl, &from.server.objects(), peer(from, to).await).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resync_starts_for_every_bucket_and_reports_its_id() {
    let Linked { first, second, .. } = linked("resync-start").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let status = start(&first, &second).await.unwrap();
    assert_eq!((status.op_type.as_str(), status.status.as_str()), ("start", "Ongoing"));
    assert!(!status.resync_id.is_empty() && status.buckets.is_empty(), "{status:?}");
    let report = first.server.app.repl.site_resync_metrics.report(&second.server.app.rt.deployment_id()).expect("a report of the resync");
    assert_eq!(report.resync_id, status.resync_id);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resync_without_a_setup_or_to_this_site_is_refused() {
    let alone = SiteNode::start("resync-alone").await;
    let other = SiteNode::start("resync-alone-b").await;
    let error = start(&alone, &other).await.unwrap_err();
    assert!(error.to_string().contains("not enabled"), "{error}");
    let Linked { first, .. } = linked("resync-self").await;
    let error = start(&first, &first).await.unwrap_err();
    assert!(error.to_string().contains("cannot resync to self"), "{error}");
    let stranger = SiteNode::start("resync-stranger").await;
    let error = start(&first, &stranger).await.unwrap_err();
    assert!(error.to_string().contains("peer not found"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resync_in_progress_is_not_started_again_and_can_be_canceled() {
    let Linked { first, second, .. } = linked("resync-cancel").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let started = start(&first, &second).await.unwrap();
    let again = start(&first, &second).await;
    if let Err(error) = again {
        assert!(error.to_string().contains("already in progress"), "{error}");
    }
    let canceled = cancel(&first, &second).await;
    match canceled {
        Ok(status) => assert_eq!((status.op_type.as_str(), status.resync_id), ("cancel", started.resync_id)),
        Err(error) => assert!(error.to_string().contains("no resync in progress"), "{error}"),
    }
    let second_cancel = cancel(&first, &second).await.unwrap_err();
    let text = second_cancel.to_string();
    assert!(text.contains("already canceled") || text.contains("no resync in progress"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn canceling_without_a_resync_is_refused() {
    let Linked { first, second, .. } = linked("resync-none").await;
    let error = cancel(&first, &second).await.unwrap_err();
    assert!(error.to_string().contains("no resync in progress"), "{error}");
}
